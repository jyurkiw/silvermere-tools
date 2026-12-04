//! Changes to one character: `smt character <who> add ...` and `set location`.
//!
//! These write straight to the database; the server must be stopped (it would write its
//! own copy of the character back over them).

use crate::characters::{find, full_name};
use crate::cli::Gain;
use crate::db::{Arg, Db, int, text};
use crate::{Error, Result};

/// A billion: the 1.11 experience pair's split.
const BILLION: u64 = 1_000_000_000;

/// The character's name, for the report.
async fn name(db: &Db, id: i64) -> Result<String> {
    let r = db
        .row(
            "SELECT firstname, lastname FROM characters WHERE id = $1",
            &[Arg::Int(id)],
        )
        .await?
        .expect("found a moment ago");
    Ok(full_name(&text(&r, "firstname")?, &text(&r, "lastname")?))
}

/// `add <coin|xp> <amount>`.
pub async fn add(db: &Db, who: &str, what: Gain, amount: u64) -> Result<String> {
    let id = find(db, who).await?;
    let coin = match what {
        Gain::Copper => "copper",
        Gain::Silver => "silver",
        Gain::Gold => "gold",
        Gain::Platinum => "platinum",
        Gain::Runic => "runic",
        Gain::Xp => return add_xp(db, id, amount).await,
    };
    let r = db
        .row(
            &format!("SELECT {coin} FROM characters WHERE id = $1"),
            &[Arg::Int(id)],
        )
        .await?
        .expect("found a moment ago");
    let had = int(&r, coin)? as u64;
    // The game holds each coin in 32 bits.
    let now = had
        .checked_add(amount)
        .filter(|n| *n <= u64::from(u32::MAX))
        .ok_or_else(|| {
            Error::Invalid(format!(
                "{had} + {amount} {coin} is more than a character can carry ({})",
                u32::MAX
            ))
        })?;
    db.exec(
        &format!("UPDATE characters SET {coin} = $1 WHERE id = $2"),
        &[Arg::Int(now as i64), Arg::Int(id)],
    )
    .await?;
    Ok(format!(
        "{}: {amount} {coin} added, {now} now.",
        name(db, id).await?
    ))
}

/// Experience, as the game adds it: the old 32-bit total `exp` (which wraps) and the 1.11
/// billions pair `expbil`/`exprem`. No training cap: this is the sysop's say.
async fn add_xp(db: &Db, id: i64, amount: u64) -> Result<String> {
    let r = db
        .row(
            "SELECT exp, expbil, exprem FROM characters WHERE id = $1",
            &[Arg::Int(id)],
        )
        .await?
        .expect("found a moment ago");
    let exp = int(&r, "exp")? as u64;
    let total = int(&r, "expbil")? as u64 * BILLION + int(&r, "exprem")? as u64;
    let now = total
        .checked_add(amount)
        .filter(|n| n / BILLION <= u64::from(u32::MAX))
        .ok_or_else(|| Error::Invalid(format!("{amount} experience is too much")))?;
    let exp = (exp + amount % (1 << 32)) % (1 << 32);
    db.exec(
        "UPDATE characters SET exp = $1, expbil = $2, exprem = $3 WHERE id = $4",
        &[
            Arg::Int(exp as i64),
            Arg::Int((now / BILLION) as i64),
            Arg::Int((now % BILLION) as i64),
            Arg::Int(id),
        ],
    )
    .await?;
    Ok(format!(
        "{}: {amount} experience added, {now} now.",
        name(db, id).await?
    ))
}

/// `map/room` as two numbers.
pub fn parse_place(place: &str) -> Result<(i64, i64)> {
    let bad = || Error::Invalid(format!("{place} isn't a map/room such as 1/14"));
    let (m, r) = place.split_once('/').ok_or_else(bad)?;
    let m: i64 = m.trim().parse().map_err(|_| bad())?;
    let r: i64 = r.trim().parse().map_err(|_| bad())?;
    if m < 0 || r < 0 {
        return Err(bad());
    }
    Ok((m, r))
}

/// `set location <map/room>`.
pub async fn set_location(db: &Db, who: &str, place: &str) -> Result<String> {
    let (map, room) = parse_place(place)?;
    let id = find(db, who).await?;
    let found = db
        .row(
            "SELECT name FROM rooms WHERE map = $1 AND room = $2",
            &[Arg::Int(map), Arg::Int(room)],
        )
        .await?;
    let Some(r) = found else {
        let map_exists = db
            .row("SELECT room FROM rooms WHERE map = $1", &[Arg::Int(map)])
            .await?
            .is_some();
        return Err(Error::NotFound(if map_exists {
            format!("invalid room: map {map} has no room {room}")
        } else {
            format!("invalid map: there is no map {map}")
        }));
    };
    db.exec(
        "UPDATE characters SET map = $1, room = $2 WHERE id = $3",
        &[Arg::Int(map), Arg::Int(room), Arg::Int(id)],
    )
    .await?;
    Ok(format!(
        "{} is now in {map}/{room}, {}.",
        name(db, id).await?,
        text(&r, "name")?
    ))
}

#[cfg(test)]
mod tests {
    use super::parse_place;

    #[test]
    fn places_are_map_slash_room() {
        assert_eq!(parse_place("1/14").unwrap(), (1, 14));
        assert_eq!(parse_place("12/2096").unwrap(), (12, 2096));
        for bad in ["1", "1/", "/14", "a/14", "1/14/2", "-1/14", "1/-3", ""] {
            assert!(parse_place(bad).is_err(), "{bad}");
        }
    }
}
