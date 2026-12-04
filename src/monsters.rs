//! `smt mon(ster) search|disp(lay)|loc(ation)`.

use silvermere_types::names::{ALIGNMENTS, FOLLOW_TYPES, MONSTER_TYPES};
use sqlx::any::AnyRow;

use crate::db::{Arg, Db, int, text};
use crate::lookup::{find, like, named};
use crate::wealth::{Purse, summary};
use crate::{Result, table};

/// The experience a kill is worth: the record's `exp` times its `level`, as combat works
/// it out.
fn kill_exp(r: &AnyRow) -> Result<i64> {
    Ok(int(r, "exp")?.max(0) * int(r, "level")?)
}

/// `smt monster search <pattern>`: number, name, experience, hit points and armour class.
pub async fn search(db: &Db, pattern: &str) -> Result<String> {
    let rows = db
        .rows(
            "SELECT number, name, exp, level, maxhp, ac FROM monsters \
             WHERE lower(name) LIKE lower($1) ESCAPE '\\' ORDER BY number",
            &[like(pattern).into()],
        )
        .await?;
    let mut out = Vec::new();
    for r in &rows {
        out.push(vec![
            int(r, "number")?.to_string(),
            text(r, "name")?,
            kill_exp(r)?.to_string(),
            int(r, "maxhp")?.to_string(),
            int(r, "ac")?.to_string(),
        ]);
    }
    Ok(table::render(&["ID", "Name", "XP", "HP", "AC"], out))
}

/// The name of item `n`, with its number, or "-" for none.
async fn item_name(db: &Db, n: i64) -> Result<String> {
    thing_name(db, "items", n).await
}

async fn thing_name(db: &Db, table: &str, n: i64) -> Result<String> {
    if n == 0 {
        return Ok("-".into());
    }
    let r = db
        .row(
            &format!("SELECT name FROM {table} WHERE number = $1"),
            &[Arg::Int(n)],
        )
        .await?;
    Ok(match r {
        Some(r) => format!("{} ({n})", text(&r, "name")?),
        None => format!("#{n} (missing)"),
    })
}

/// `smt monster display <who>`: the monster's record.
pub async fn display(db: &Db, who: &str) -> Result<String> {
    let n = find(db, "monsters", who, "monster").await?;
    let r = db
        .row("SELECT * FROM monsters WHERE number = $1", &[Arg::Int(n)])
        .await?
        .expect("found a moment ago");
    let i = |c: &str| int(&r, c);
    let purse = Purse {
        copper: i("cash_copper")?,
        silver: i("cash_silver")?,
        gold: i("cash_gold")?,
        platinum: i("cash_platinum")?,
        runic: i("cash_runic")?,
    };
    let desc: Vec<String> = ["desc0", "desc1", "desc2", "desc3"]
        .iter()
        .map(|c| text(&r, c))
        .collect::<Result<Vec<_>>>()?
        .into_iter()
        .filter(|l| !l.trim().is_empty())
        .collect();
    let mut rows = vec![
        ("Number", n.to_string()),
        ("Name", text(&r, "name")?),
        ("Type", named(MONSTER_TYPES, i("montype")?)),
        ("XP", kill_exp(&r)?.to_string()),
        ("Exp x level", format!("{} x {}", i("exp")?, i("level")?)),
        ("HP", i("maxhp")?.to_string()),
        ("HP regen", i("hpregen")?.to_string()),
        ("Energy", i("energy")?.to_string()),
        ("AC / DR", format!("{} / {}", i("ac")?, i("dr")?)),
        ("Magic resistance", i("magicres")?.to_string()),
        ("Backstab defence", i("bsdefense")?.to_string()),
        ("Alignment", named(ALIGNMENTS, i("alignment")?)),
        ("Undead", yes_no(i("undead")?)),
        ("Follows", format!("{}%", i("followpct")?)),
        ("Group role", named(FOLLOW_TYPES, i("grouprole")?)),
        ("Generation index", i("genindex")?.to_string()),
        ("Most alive", i("maxalive")?.to_string()),
        ("Regenerates", format!("{} hours", i("regenhrs")?)),
        ("Charm level", i("charmlvl")?.to_string()),
        ("Weapon", item_name(db, i("weapon")?).await?),
        ("Worn item", item_name(db, i("wornitem")?).await?),
        ("Most cash", summary(purse.copper_value())),
        (
            "Death spell",
            thing_name(db, "spells", i("deathspell")?).await?,
        ),
        (
            "Create spell",
            thing_name(db, "spells", i("createspell")?).await?,
        ),
    ];
    for (k, v) in attacks(db, n).await? {
        rows.push((k, v));
    }
    for (k, v) in carried(db, n).await? {
        rows.push((k, v));
    }
    for (k, v) in spells(db, n).await? {
        rows.push((k, v));
    }
    if !desc.is_empty() {
        rows.push(("Description", desc.join("\n")));
    }
    Ok(table::render(
        &["Field", "Value"],
        rows.into_iter()
            .map(|(k, v)| vec![k.to_string(), v])
            .collect(),
    ))
}

fn yes_no(v: i64) -> String {
    if v != 0 { "yes" } else { "no" }.into()
}

async fn attacks(db: &Db, n: i64) -> Result<Vec<(&'static str, String)>> {
    let rows = db
        .rows(
            "SELECT kind, accuracy, pct, min, max, energy FROM monster_attacks \
             WHERE monster = $1 AND kind <> 0 \
             AND NOT (accuracy = 0 AND pct = 0 AND min = 0 AND max = 0) ORDER BY slot",
            &[Arg::Int(n)],
        )
        .await?;
    let mut out = Vec::new();
    for r in &rows {
        let (acc, pct, min, max) = (
            int(r, "accuracy")?,
            int(r, "pct")?,
            int(r, "min")?,
            int(r, "max")?,
        );
        let line = match int(r, "kind")? {
            2 => format!(
                "spell {}, cast {min}% at level {max}, up to {pct}%",
                thing_name(db, "spells", acc).await?
            ),
            3 => format!("rob, accuracy {acc}, up to {pct}%"),
            _ => format!(
                "hit {min}-{max}, accuracy {acc}, energy {}, up to {pct}%",
                int(r, "energy")?
            ),
        };
        out.push(("Attack", line));
    }
    Ok(out)
}

async fn carried(db: &Db, n: i64) -> Result<Vec<(&'static str, String)>> {
    let rows = db
        .rows(
            "SELECT item, pct FROM monster_items WHERE monster = $1 AND item <> 0 ORDER BY slot",
            &[Arg::Int(n)],
        )
        .await?;
    let mut out = Vec::new();
    for r in &rows {
        out.push((
            "Carries",
            format!(
                "{}, {}%",
                item_name(db, int(r, "item")?).await?,
                int(r, "pct")?
            ),
        ));
    }
    Ok(out)
}

async fn spells(db: &Db, n: i64) -> Result<Vec<(&'static str, String)>> {
    let rows = db
        .rows(
            "SELECT spell, pct, level FROM monster_spells WHERE monster = $1 AND spell <> 0 \
             ORDER BY slot",
            &[Arg::Int(n)],
        )
        .await?;
    let mut out = Vec::new();
    for r in &rows {
        out.push((
            "Casts",
            format!(
                "{} at level {}, up to {}%",
                thing_name(db, "spells", int(r, "spell")?).await?,
                int(r, "level")?,
                int(r, "pct")?
            ),
        ));
    }
    Ok(out)
}

/// The room type of a Lair.
const ROOM_LAIR: i64 = 3;

/// `smt monster location <who>`: the lairs that can make the monster. A lair makes its own
/// generation monster if it names one; otherwise it picks from the monsters of its group
/// (any, for -1) whose generation index is inside its level range (a lower limit of 0 is no
/// limit), and makes none when its upper limit is 0.
pub async fn location(db: &Db, who: &str) -> Result<String> {
    let n = find(db, "monsters", who, "monster").await?;
    let m = db
        .row(
            "SELECT name, montype, genindex FROM monsters WHERE number = $1",
            &[Arg::Int(n)],
        )
        .await?
        .expect("found a moment ago");
    let rows = db
        .rows(
            "SELECT map, room, name FROM rooms WHERE room_type = $1 AND ( \
               genmonster = $2 OR (genmonster = 0 AND maxlevel <> 0 \
                 AND (mongroup = -1 OR mongroup = $3) \
                 AND minlevel <= $4 AND maxlevel >= $4)) \
             ORDER BY map, room",
            &[
                Arg::Int(ROOM_LAIR),
                Arg::Int(n),
                Arg::Int(int(&m, "montype")?),
                Arg::Int(int(&m, "genindex")?),
            ],
        )
        .await?;
    if rows.is_empty() {
        return Ok(format!("{} ({n}) has no lairs.", text(&m, "name")?));
    }
    let mut out = Vec::new();
    for r in &rows {
        out.push(vec![
            int(r, "map")?.to_string(),
            int(r, "room")?.to_string(),
            text(r, "name")?,
        ]);
    }
    Ok(table::render(&["Map", "Room", "Room name"], out))
}
