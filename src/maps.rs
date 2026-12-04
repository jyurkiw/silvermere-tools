//! `smt map list`, `smt map <map> list` and `smt map <map> search <pattern>`.
//!
//! The world records no names for its maps, only the map number of each room, so a map is
//! shown with its room count and its most common room name.

use crate::db::{Arg, Db, int, text};
use crate::lookup::like;
use crate::{Error, Result, table};

/// The room type of a Lair.
const ROOM_LAIR: i64 = 3;

/// `smt map list`: each map's number, room count and most common room name.
pub async fn list(db: &Db) -> Result<String> {
    let counts = db
        .rows(
            "SELECT map, name, COUNT(*) AS n FROM rooms GROUP BY map, name ORDER BY map, n DESC, name",
            &[],
        )
        .await?;
    // map -> (rooms, the commonest name)
    let mut maps: Vec<(i64, i64, String)> = Vec::new();
    for r in &counts {
        let (map, n) = (int(r, "map")?, int(r, "n")?);
        match maps.last_mut() {
            Some(m) if m.0 == map => m.1 += n,
            _ => maps.push((map, n, text(r, "name")?)),
        }
    }
    Ok(table::render(
        &["Map", "Rooms", "Most common room name"],
        maps.into_iter()
            .map(|(m, n, name)| vec![m.to_string(), n.to_string(), name])
            .collect(),
    ))
}

/// The map's number, if it has rooms.
async fn map(db: &Db, which: &str) -> Result<i64> {
    let n: i64 = which
        .parse()
        .map_err(|_| Error::Invalid(format!("{which} isn't a map number")))?;
    match db
        .row("SELECT room FROM rooms WHERE map = $1", &[Arg::Int(n)])
        .await?
    {
        Some(_) => Ok(n),
        None => Err(Error::NotFound(format!("there is no map {n}"))),
    }
}

/// `smt map <map> list`: the map's room names and how many rooms have each.
pub async fn names(db: &Db, which: &str) -> Result<String> {
    let n = map(db, which).await?;
    let rows = db
        .rows(
            "SELECT name, COUNT(*) AS n FROM rooms WHERE map = $1 GROUP BY name ORDER BY name",
            &[Arg::Int(n)],
        )
        .await?;
    let mut out = Vec::new();
    for r in &rows {
        out.push(vec![text(r, "name")?, int(r, "n")?.to_string()]);
    }
    Ok(table::render(&["Room name", "Rooms"], out))
}

/// `smt map <map> search <pattern>`: the map's rooms whose name matches: number, name, the
/// room's own monster (its NPC) and whether it is a lair.
pub async fn search(db: &Db, which: &str, pattern: &str) -> Result<String> {
    let n = map(db, which).await?;
    let rows = db
        .rows(
            "SELECT r.room, r.name, r.room_type, r.specmon, m.name AS npc FROM rooms r \
             LEFT JOIN monsters m ON m.number = r.specmon \
             WHERE r.map = $1 AND lower(r.name) LIKE lower($2) ESCAPE '\\' ORDER BY r.room",
            &[Arg::Int(n), like(pattern).into()],
        )
        .await?;
    let mut out = Vec::new();
    for r in &rows {
        let npc = match int(r, "specmon")? {
            0 => "-".to_string(),
            m => {
                use sqlx::Row;
                r.try_get::<Option<String>, _>("npc")?
                    .unwrap_or_else(|| format!("#{m} (missing)"))
            }
        };
        out.push(vec![
            int(r, "room")?.to_string(),
            text(r, "name")?,
            npc,
            (int(r, "room_type")? == ROOM_LAIR).to_string(),
        ]);
    }
    Ok(table::render(&["Room", "Name", "NPC", "Lair"], out))
}
