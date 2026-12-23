//! Changing a character: the coins carried and the bank balances, for the page's edit forms,
//! and the lock every change of smt's is made under.
//!
//! The server keeps the world in memory and writes it back, so nothing may be changed while
//! it runs. It holds a lock on its database for as long as it does ([`WriterGuard`]);
//! [`lock`] takes the same one, and refuses when it can't.

use serde::{Deserialize, Serialize};
use silvermere_db::{TryAcquire, WriterGuard};

use crate::characters::full_name;
use crate::db::{Arg, Db, Tx, int, text};
use crate::{Error, Result};

/// The tables a running server writes, by what it saves in them (`silvermere_db::Write`).
/// None of them gets a general edit form: a field in one is changed only by an action written
/// for it, under [`lock`]. `tests/edit.rs` holds this list against the server's.
pub const REWRITTEN: &[(&str, &[&str])] = &[
    (
        "RoomState",
        &["room_state", "room_floor_items", "room_monsters"],
    ),
    ("ShopStock", &["shop_stock"]),
    ("MonsterState", &["monster_state"]),
    ("ItemActive", &["items"]),
    (
        "ActiveMonster",
        &[
            "active_monsters",
            "active_monster_hunters",
            "active_monster_items",
            "active_monster_spells",
            "active_monster_trail",
        ],
    ),
    (
        "Character",
        &[
            "characters",
            "character_abilities",
            "character_inventory",
            "character_keys",
            "character_spellbook",
            "character_spells_cast",
            "character_trail",
            "character_worn",
        ],
    ),
    ("Profile", &["character_profiles"]),
    ("EvilPoints", &["evil_points"]),
    ("ScriptState", &["script_state"]),
    ("ScriptWorldState", &["script_world_state"]),
    // the packs' own tables, each in its pack's schema
    ("PackRow", &[]),
    ("BankBook", &["bank_books"]),
    ("Gang", &["gangs"]),
    ("ItemOwnership", &["item_ownership"]),
    ("Event", &["events"]),
];

/// Takes the server's lock on the database at `url`, held until it's dropped or released.
/// An error when a server (or another change) has it.
pub async fn lock(url: &str) -> Result<WriterGuard> {
    match WriterGuard::try_acquire(url).await? {
        TryAcquire::Taken(g) => Ok(g),
        TryAcquire::Held(by) => Err(Error::Running(by)),
    }
}

/// The coins carried.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Coins {
    pub copper: u32,
    pub silver: u32,
    pub gold: u32,
    pub platinum: u32,
    pub runic: u32,
}

impl Coins {
    fn columns(&self) -> [(&'static str, u32); 5] {
        [
            ("copper", self.copper),
            ("silver", self.silver),
            ("gold", self.gold),
            ("platinum", self.platinum),
            ("runic", self.runic),
        ]
    }
}

/// A bank book: what's on deposit at a bank, in copper.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Book {
    /// The bank's shop number.
    pub bank: i64,
    pub balance: u32,
}

/// What a character owns in money.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Money {
    pub coins: Coins,
    /// The books the character has, by bank.
    pub books: Vec<Book>,
}

fn coin(n: i64, what: &str) -> Result<u32> {
    u32::try_from(n).map_err(|_| Error::Invalid(format!("the database has {n} for {what}")))
}

/// The character's name, account and money.
async fn read(tx: &mut Tx, id: i64) -> Result<(String, i64, Money)> {
    let c = tx
        .row(
            "SELECT firstname, lastname, account_id, copper, silver, gold, platinum, runic \
             FROM characters WHERE id = $1",
            &[Arg::Int(id)],
        )
        .await?
        .ok_or_else(|| Error::NotFound(format!("no character {id}")))?;
    let account = int(&c, "account_id")?;
    let of = |k: &str| coin(int(&c, k)?, k);
    let coins = Coins {
        copper: of("copper")?,
        silver: of("silver")?,
        gold: of("gold")?,
        platinum: of("platinum")?,
        runic: of("runic")?,
    };
    let books = tx
        .rows(
            "SELECT bank, balance FROM bank_books WHERE account_id = $1 ORDER BY bank",
            &[Arg::Int(account)],
        )
        .await?
        .iter()
        .map(|b| {
            Ok(Book {
                bank: int(b, "bank")?,
                balance: coin(int(b, "balance")?, "a bank balance")?,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let name = full_name(&text(&c, "firstname")?, &text(&c, "lastname")?);
    Ok((name, account, Money { coins, books }))
}

/// The money of character `id`, as it is in the database now.
pub async fn money(db: &Db, id: i64) -> Result<Money> {
    Ok(read(&mut db.begin().await?, id).await?.2)
}

/// Sets the coins and balances of character `id` to `now`. Nothing is changed when they
/// aren't `was` any more, or when `now` has other books than the character does: opening and
/// closing one is the game's business. Call it under [`lock`].
pub async fn set_money(db: &Db, id: i64, was: &Money, now: &Money) -> Result<String> {
    let mut tx = db.begin().await?;
    let (name, account, have) = read(&mut tx, id).await?;
    if have != *was {
        return Err(Error::Changed(format!(
            "{name}'s money isn't what this form was filled from. Nothing was saved"
        )));
    }
    if !now
        .books
        .iter()
        .map(|b| b.bank)
        .eq(have.books.iter().map(|b| b.bank))
    {
        return Err(Error::Invalid(format!(
            "{name} doesn't have those bank books: a new one is opened in the game"
        )));
    }
    for (k, n) in now.coins.columns() {
        tx.exec(
            &format!("UPDATE characters SET {k} = $1 WHERE id = $2"),
            &[Arg::Int(i64::from(n)), Arg::Int(id)],
        )
        .await?;
    }
    for b in &now.books {
        tx.exec(
            "UPDATE bank_books SET balance = $1 WHERE account_id = $2 AND bank = $3",
            &[
                Arg::Int(i64::from(b.balance)),
                Arg::Int(account),
                Arg::Int(b.bank),
            ],
        )
        .await?;
    }
    tx.commit().await?;
    Ok(format!("{name}'s money is saved."))
}
