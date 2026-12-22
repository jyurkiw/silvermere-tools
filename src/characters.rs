//! The characters: `smt characters [full|locations]` and `smt character <who> ...`.

use silvermere_rules::evil::legal_level;
use silvermere_rules::progression::{big_exp_total, new_calc_exp_needed};
use silvermere_types::records::BigExp;
use sqlx::any::AnyRow;

use crate::cli::View;
use crate::db::{Arg, Db, int, text};
use crate::wealth::{Purse, summary};
use crate::{Error, Result, table};

/// "First Last", or the first name alone.
pub fn full_name(first: &str, last: &str) -> String {
    format!("{first} {last}").trim().to_string()
}

/// The character `who` names: an ID, or the first character (by ID) whose first name is
/// `who`, or failing that starts with it, case ignored.
pub async fn find(db: &Db, who: &str) -> Result<i64> {
    let found = if let Ok(id) = who.parse::<i64>() {
        db.row("SELECT id FROM characters WHERE id = $1", &[Arg::Int(id)])
            .await?
    } else {
        let exact = db
            .row(
                "SELECT id FROM characters WHERE lower(firstname) = lower($1) ORDER BY id",
                &[who.into()],
            )
            .await?;
        match exact {
            Some(r) => Some(r),
            None => {
                db.row(
                    "SELECT id FROM characters WHERE lower(firstname) LIKE lower($1) \
                     ESCAPE '\\' ORDER BY id",
                    &[format!("{}%", like_escape(who)).into()],
                )
                .await?
            }
        }
    };
    match found {
        Some(r) => int(&r, "id"),
        None => Err(Error::NotFound(format!("no character {who}"))),
    }
}

/// `s` with LIKE's wildcards taken literally.
pub fn like_escape(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

/// `smt characters [view]`: every character.
pub async fn list(db: &Db, view: Option<&View>) -> Result<String> {
    show(db, view, None).await
}

/// `smt character <who> [view]`: one character.
pub async fn one(db: &Db, who: &str, view: Option<&View>) -> Result<String> {
    let id = find(db, who).await?;
    show(db, view, Some(id)).await
}

const FULL: &str = "SELECT c.id, c.firstname, c.lastname, c.level, c.map, c.room, c.evil, \
    c.expbil, c.exprem, c.copper, c.silver, c.gold, c.platinum, c.runic, \
    cl.name AS class_name, cl.exp AS class_exp, ra.exp AS race_exp \
    FROM characters c \
    LEFT JOIN classes cl ON cl.number = c.class \
    LEFT JOIN races ra ON ra.number = c.race";

const LOCATIONS: &str = "SELECT c.id, c.firstname, c.lastname, c.map, c.room, r.name AS room_name \
    FROM characters c LEFT JOIN rooms r ON r.map = c.map AND r.room = c.room";

const NAMES: &str = "SELECT c.id, c.firstname, c.lastname FROM characters c";

async fn show(db: &Db, view: Option<&View>, id: Option<i64>) -> Result<String> {
    let base = match view {
        None => NAMES,
        Some(View::Full) => FULL,
        Some(View::Locations) => LOCATIONS,
    };
    let (sql, args) = match id {
        Some(id) => (format!("{base} WHERE c.id = $1"), vec![Arg::Int(id)]),
        None => (format!("{base} ORDER BY c.id"), vec![]),
    };
    let rows = db.rows(&sql, &args).await?;
    let mut out = Vec::new();
    for r in &rows {
        out.push(match view {
            None => vec![int(r, "id")?.to_string(), name(r)?],
            Some(View::Full) => full_row(r)?,
            Some(View::Locations) => vec![
                int(r, "id")?.to_string(),
                name(r)?,
                int(r, "map")?.to_string(),
                int(r, "room")?.to_string(),
                opt_text(r, "room_name")?.unwrap_or_else(|| "(no such room)".into()),
            ],
        });
    }
    let headers: &[&str] = match view {
        None => &["ID", "Name"],
        Some(View::Full) => &[
            "ID",
            "Name",
            "Class",
            "Level",
            "Map",
            "Room",
            "Wealth",
            "Exp",
            "To next",
            "Alignment",
        ],
        Some(View::Locations) => &["ID", "Name", "Map", "Room", "Room name"],
    };
    Ok(table::render(headers, out))
}

fn name(r: &AnyRow) -> Result<String> {
    Ok(full_name(&text(r, "firstname")?, &text(r, "lastname")?))
}

fn opt_text(r: &AnyRow, col: &str) -> Result<Option<String>> {
    use sqlx::Row;
    Ok(r.try_get::<Option<String>, _>(col)?)
}

fn opt_int(r: &AnyRow, col: &str) -> Result<Option<i64>> {
    use sqlx::Row;
    Ok(r.try_get::<Option<i64>, _>(col)?)
}

/// The experience still needed for level `level` + 1, for the race and class experience
/// percentages added (`modifier`), when `have` is held. Shared by the CLI and the web page.
pub fn exp_to_next(level: i64, modifier: i64, have: u64) -> u64 {
    let need = big_exp_total(new_calc_exp_needed(level as i16, modifier as i16));
    need.saturating_sub(have)
}

fn full_row(r: &AnyRow) -> Result<Vec<String>> {
    let level = int(r, "level")?;
    let exp = BigExp {
        expbil: int(r, "expbil")? as u32,
        exprem: int(r, "exprem")? as u32,
    };
    let have = big_exp_total(exp);
    // The experience for the next level, from the race's and class's percentages, as the
    // character sheet works it out; unknown without both.
    let to_next = match (opt_int(r, "class_exp")?, opt_int(r, "race_exp")?) {
        (Some(c), Some(ra)) => exp_to_next(level, c + ra, have).to_string(),
        _ => "?".into(),
    };
    let purse = Purse {
        copper: int(r, "copper")?,
        silver: int(r, "silver")?,
        gold: int(r, "gold")?,
        platinum: int(r, "platinum")?,
        runic: int(r, "runic")?,
    };
    Ok(vec![
        int(r, "id")?.to_string(),
        name(r)?,
        opt_text(r, "class_name")?.unwrap_or_else(|| "?".into()),
        level.to_string(),
        int(r, "map")?.to_string(),
        int(r, "room")?.to_string(),
        summary(purse.copper_value()),
        have.to_string(),
        to_next,
        legal_level(int(r, "evil")? as i16).name().to_string(),
    ])
}
