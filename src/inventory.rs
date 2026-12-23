//! `smt item grant` and `smt item remove`: copies of an item into or out of a character's
//! inventory, as the game's own `add_item_to_inventory` and `remove_item_from_record` do.
//!
//! - A key goes on the key ring (the first `nkeyslots` slots, at most 50); anything else
//!   into the first free of the 100 inventory slots. A new copy has the item's charges.
//! - The weight carried goes up or down by the item's weight. (smt doesn't refuse a load
//!   the character can't carry: that's the sysop's call.)
//! - A limited item (`limit_copies` not 0) records each copy's holder in `item_ownership`
//!   and counts it in the item's `active`; a grant needs a copy free.
//! - A removal takes inventory copies first, then keys. When the last carried copy of a
//!   wielded or worn item goes, it's taken off with its abilities (the hit points it gave
//!   and the spells it taught), and a readied light that goes takes its light with it.
//!
//! Everything happens in one transaction: a grant that can't be done in full changes
//! nothing.

use silvermere_types::enums::{Ability, OwnerKind};
use silvermere_types::{NINVITEMS, NKEYS};

use crate::characters::{find as find_character, full_name};
use crate::db::{Arg, Db, Tx, int, text};
use crate::lookup::find as find_thing;
use crate::{Error, Result};

/// The item type of a key.
const ITEM_KEY: i64 = 7;

/// The item, the character, and what's needed of both.
struct Parties {
    item: i64,
    item_name: String,
    item_type: i64,
    weight: i64,
    charges: i64,
    limit: i64,
    active: i64,
    character: i64,
    character_name: String,
    userid: String,
    nkeyslots: i64,
}

async fn parties(db: &Db, tx: &mut Tx, item: &str, who: &str) -> Result<Parties> {
    let n = find_thing(db, "items", item, "item").await?;
    let id = find_character(db, who).await?;
    let i = tx
        .row(
            "SELECT name, item_type, weight, charges, limit_copies, active FROM items \
             WHERE number = $1",
            &[Arg::Int(n)],
        )
        .await?
        .expect("found a moment ago");
    let c = tx
        .row(
            "SELECT firstname, lastname, userid, nkeyslots FROM characters WHERE id = $1",
            &[Arg::Int(id)],
        )
        .await?
        .expect("found a moment ago");
    Ok(Parties {
        item: n,
        item_name: text(&i, "name")?,
        item_type: int(&i, "item_type")?,
        weight: int(&i, "weight")?,
        charges: int(&i, "charges")?,
        limit: int(&i, "limit_copies")?,
        active: int(&i, "active")?,
        character: id,
        character_name: full_name(&text(&c, "firstname")?, &text(&c, "lastname")?),
        userid: text(&c, "userid")?,
        nkeyslots: int(&c, "nkeyslots")?,
    })
}

/// The used slots of a character's inventory or key ring.
async fn used(tx: &mut Tx, table: &str, id: i64) -> Result<Vec<(i64, i64)>> {
    let rows = tx
        .rows(
            &format!(
                "SELECT slot, item FROM {table} WHERE character_id = $1 AND item <> 0 \
                 ORDER BY slot"
            ),
            &[Arg::Int(id)],
        )
        .await?;
    rows.iter()
        .map(|r| Ok((int(r, "slot")?, int(r, "item")?)))
        .collect()
}

/// Adds `delta` to the weight carried, unsigned 16-bit as the game keeps it.
async fn carry(tx: &mut Tx, id: i64, delta: i64) -> Result<()> {
    let r = tx
        .row("SELECT wgt FROM characters WHERE id = $1", &[Arg::Int(id)])
        .await?
        .expect("the character");
    let wgt = (int(&r, "wgt")? + delta).rem_euclid(1 << 16);
    tx.exec(
        "UPDATE characters SET wgt = $1 WHERE id = $2",
        &[Arg::Int(wgt), Arg::Int(id)],
    )
    .await?;
    Ok(())
}

/// An item as the server has it: a pack's own, or one a pack changed, isn't in the game's
/// database as such.
#[derive(Debug, Clone)]
pub struct Thing {
    pub number: i64,
    pub name: String,
    pub item_type: i64,
    pub weight: i64,
    pub charges: i64,
    pub limit: i64,
}

/// Gives character `id` `count` copies of `thing`, by the rules of `smt item grant`. Call it
/// under [`crate::edit::lock`].
pub async fn give(db: &Db, thing: &Thing, id: i64, count: u32) -> Result<String> {
    let mut tx = db.begin().await?;
    let c = tx
        .row(
            "SELECT firstname, lastname, userid, nkeyslots FROM characters WHERE id = $1",
            &[Arg::Int(id)],
        )
        .await?
        .ok_or_else(|| Error::NotFound(format!("no character {id}")))?;
    // a pack's item has no row to count its copies in, but each has its record
    let active = match tx
        .row(
            "SELECT active AS n FROM items WHERE number = $1",
            &[Arg::Int(thing.number)],
        )
        .await?
    {
        Some(r) => int(&r, "n")?,
        None => {
            let r = tx
                .row(
                    "SELECT count(*) AS n FROM item_ownership WHERE itemnum = $1",
                    &[Arg::Int(thing.number)],
                )
                .await?
                .expect("an aggregate row");
            int(&r, "n")?
        }
    };
    let p = Parties {
        item: thing.number,
        item_name: thing.name.clone(),
        item_type: thing.item_type,
        weight: thing.weight,
        charges: thing.charges,
        limit: thing.limit,
        active,
        character: id,
        character_name: full_name(&text(&c, "firstname")?, &text(&c, "lastname")?),
        userid: text(&c, "userid")?,
        nkeyslots: int(&c, "nkeyslots")?,
    };
    add(tx, p, count).await
}

/// `smt item grant <item> <character> [count]`.
pub async fn grant(db: &Db, item: &str, who: &str, count: u32) -> Result<String> {
    let mut tx = db.begin().await?;
    let p = parties(db, &mut tx, item, who).await?;
    add(tx, p, count).await
}

/// Puts `count` copies into the pack or on the key ring, and keeps it.
async fn add(mut tx: Tx, p: Parties, count: u32) -> Result<String> {
    let count = i64::from(count);
    if p.limit != 0 && p.active + count > p.limit {
        return Err(Error::Invalid(format!(
            "{} is limited to {} copies and {} are in play",
            p.item_name, p.limit, p.active
        )));
    }
    let (table, slots) = if p.item_type == ITEM_KEY {
        ("character_keys", p.nkeyslots.clamp(0, NKEYS as i64))
    } else {
        ("character_inventory", NINVITEMS as i64)
    };
    let taken: Vec<i64> = used(&mut tx, table, p.character)
        .await?
        .into_iter()
        .map(|(s, _)| s)
        .collect();
    let free: Vec<i64> = (0..slots).filter(|s| !taken.contains(s)).collect();
    if (free.len() as i64) < count {
        let what = if table == "character_keys" {
            "key"
        } else {
            "inventory"
        };
        return Err(Error::Invalid(format!(
            "{} has {} free {what} slots",
            p.character_name,
            free.len()
        )));
    }
    for &slot in free.iter().take(count as usize) {
        // a slot emptied by the game may still have its row
        tx.exec(
            &format!("DELETE FROM {table} WHERE character_id = $1 AND slot = $2"),
            &[Arg::Int(p.character), Arg::Int(slot)],
        )
        .await?;
        tx.exec(
            &format!(
                "INSERT INTO {table} (character_id, slot, item, uses) VALUES ($1, $2, $3, $4)"
            ),
            &[
                Arg::Int(p.character),
                Arg::Int(slot),
                Arg::Int(p.item),
                Arg::Int(p.charges),
            ],
        )
        .await?;
    }
    carry(&mut tx, p.character, p.weight * count).await?;
    if p.limit != 0 {
        for _ in 0..count {
            let r = tx
                .row("SELECT MAX(id) AS m FROM item_ownership", &[])
                .await?
                .expect("an aggregate row");
            let next = {
                use sqlx::Row;
                r.try_get::<Option<i64>, _>("m")?.unwrap_or(0) + 1
            };
            tx.exec(
                "INSERT INTO item_ownership (id, itemnum, owntype, mapnum, roomnum, userid, monnum) \
                 VALUES ($1, $2, $3, 0, 0, $4, 0)",
                &[
                    Arg::Int(next),
                    Arg::Int(p.item),
                    Arg::Int(i64::from(OwnerKind::User.code())),
                    Arg::Text(p.userid.clone()),
                ],
            )
            .await?;
        }
        tx.exec(
            "UPDATE items SET active = active + $1 WHERE number = $2",
            &[Arg::Int(count), Arg::Int(p.item)],
        )
        .await?;
    }
    tx.commit().await?;
    Ok(format!(
        "{} given {count} x {} ({}).",
        p.character_name, p.item_name, p.item
    ))
}

/// The item's abilities of kind `a`.
async fn abilities(tx: &mut Tx, item: i64, a: Ability) -> Result<Vec<i64>> {
    let rows = tx
        .rows(
            "SELECT value FROM item_abilities WHERE item = $1 AND ability = $2 ORDER BY slot",
            &[Arg::Int(item), Arg::Int(i64::from(a.code()))],
        )
        .await?;
    rows.iter().map(|r| int(r, "value")).collect()
}

/// The item's abilities taken off the character (`unequip_record`): the spells it taught
/// leave the spellbook and the hit points it gave go.
async fn unequip(tx: &mut Tx, id: i64, item: i64) -> Result<()> {
    for spell in abilities(tx, item, Ability::GiveSpell).await? {
        tx.exec(
            "DELETE FROM character_spellbook WHERE character_id = $1 AND spell = $2",
            &[Arg::Int(id), Arg::Int(spell)],
        )
        .await?;
    }
    for hp in abilities(tx, item, Ability::AlterHp).await? {
        tx.exec(
            "UPDATE characters SET maxhp = maxhp - $1, hp = hp - $1 WHERE id = $2",
            &[Arg::Int(hp), Arg::Int(id)],
        )
        .await?;
    }
    Ok(())
}

/// One copy out of inventory slot `slot` (`remove_item_from_record`).
async fn take_from_inventory(tx: &mut Tx, p: &Parties, slot: i64) -> Result<()> {
    let id = p.character;
    let c = tx
        .row(
            "SELECT readied, weapon FROM characters WHERE id = $1",
            &[Arg::Int(id)],
        )
        .await?
        .expect("the character");
    if int(&c, "readied")? == slot {
        let light: i64 = abilities(tx, p.item, Ability::GenLight).await?.iter().sum();
        tx.exec(
            "UPDATE characters SET readied = -1, light = light - $1 WHERE id = $2",
            &[Arg::Int(light), Arg::Int(id)],
        )
        .await?;
    }
    tx.exec(
        "DELETE FROM character_inventory WHERE character_id = $1 AND slot = $2",
        &[Arg::Int(id), Arg::Int(slot)],
    )
    .await?;
    carry(tx, id, -p.weight).await?;
    let still_have = tx
        .row(
            "SELECT slot FROM character_inventory WHERE character_id = $1 AND item = $2",
            &[Arg::Int(id), Arg::Int(p.item)],
        )
        .await?
        .is_some();
    if still_have {
        return Ok(());
    }
    let mut unequips = 0;
    if int(&c, "weapon")? == p.item {
        tx.exec(
            "UPDATE characters SET weapon = 0 WHERE id = $1",
            &[Arg::Int(id)],
        )
        .await?;
        unequips += 1;
    }
    unequips += tx
        .exec(
            "DELETE FROM character_worn WHERE character_id = $1 AND item = $2",
            &[Arg::Int(id), Arg::Int(p.item)],
        )
        .await?;
    for _ in 0..unequips {
        unequip(tx, id, p.item).await?;
    }
    Ok(())
}

/// A limited copy given back (`limited::release`): the holder's first record goes and the
/// count goes down.
async fn release(tx: &mut Tx, p: &Parties) -> Result<()> {
    if p.limit == 0 {
        return Ok(());
    }
    let own = tx
        .row(
            "SELECT id FROM item_ownership WHERE itemnum = $1 AND owntype = $2 \
             AND lower(userid) = lower($3) ORDER BY id",
            &[
                Arg::Int(p.item),
                Arg::Int(i64::from(OwnerKind::User.code())),
                Arg::Text(p.userid.clone()),
            ],
        )
        .await?;
    if let Some(r) = own {
        tx.exec(
            "DELETE FROM item_ownership WHERE id = $1",
            &[Arg::Int(int(&r, "id")?)],
        )
        .await?;
    }
    tx.exec(
        "UPDATE items SET active = active - 1 WHERE number = $1 AND active > 0",
        &[Arg::Int(p.item)],
    )
    .await?;
    Ok(())
}

/// `smt item remove <item> <character> [count]`: up to `count` copies.
pub async fn remove(db: &Db, item: &str, who: &str, count: u32) -> Result<String> {
    let mut tx = db.begin().await?;
    let p = parties(db, &mut tx, item, who).await?;
    let mut removed = 0u32;
    while removed < count {
        let inv = used(&mut tx, "character_inventory", p.character).await?;
        if let Some(&(slot, _)) = inv.iter().find(|(_, i)| *i == p.item) {
            take_from_inventory(&mut tx, &p, slot).await?;
        } else {
            let keys = used(&mut tx, "character_keys", p.character).await?;
            let ring = p.nkeyslots.clamp(0, NKEYS as i64);
            let Some(&(slot, _)) = keys.iter().find(|(s, i)| *i == p.item && *s < ring) else {
                break;
            };
            tx.exec(
                "DELETE FROM character_keys WHERE character_id = $1 AND slot = $2",
                &[Arg::Int(p.character), Arg::Int(slot)],
            )
            .await?;
            carry(&mut tx, p.character, -p.weight).await?;
        }
        release(&mut tx, &p).await?;
        removed += 1;
    }
    if removed == 0 {
        return Err(Error::NotFound(format!(
            "{} has no {}",
            p.character_name, p.item_name
        )));
    }
    tx.commit().await?;
    Ok(format!(
        "{} lost {removed} x {} ({}).",
        p.character_name, p.item_name, p.item
    ))
}
