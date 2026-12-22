//! The Gangs tab: each gang, its members and its house.
//!
//! The tables (silvermere-db's `gangs` and `characters.gang`):
//!
//! - A gang's `leader` is the leader's first name; a character's `gang` is the gang's name.
//!   Both match without regard to case, as the server does (`eq_ignore_case`).
//! - `flags` are the `GF_*` bits: disbanded, delete at cleanup, hidden from the top gangs
//!   list, experience overflowed.
//! - A gang has no house column. The server's daily cleanup (`find_deed_holders`) gives a
//!   house to the gang of a character who carries a Gang House Deed, the deed's value being
//!   the house number (`GH_*`). The house is the room (or rooms) whose `ganghouse` is that
//!   number. This view works it out the same way, once per snapshot.

use std::collections::HashMap;

use serde_json::{Value, json};
use silvermere_types::flags::GangFlags;
use silvermere_types::names::{ABILITY_NAMES, GANG_HOUSES};

use super::raw::{R, Table};
use super::world::World;
use crate::lookup::named;

/// What each `GF_*` bit says, as the game documents it.
const FLAG_WORDS: &[(GangFlags, &str)] = &[
    (GangFlags::DISBANDED, "disbanded"),
    (GangFlags::DELETE, "deleted at cleanup"),
    (GangFlags::HIDDEN, "hidden from the top gangs list"),
    (GangFlags::OVERFLOW, "experience has overflowed"),
];

/// The names of the flags set in `bits`; bits with no name show as `bit 0x40`.
pub fn flag_words(bits: i64) -> Vec<String> {
    let known = FLAG_WORDS
        .iter()
        .fold(GangFlags::empty(), |all, (f, _)| all | *f);
    let flags = GangFlags::from_bits_retain(u32::try_from(bits).unwrap_or(0));
    let mut out: Vec<String> = FLAG_WORDS
        .iter()
        .filter(|(f, _)| flags.contains(*f))
        .map(|(_, w)| (*w).to_string())
        .collect();
    let unknown = flags.bits() & !known.bits();
    for bit in (0..32).map(|b| 1u32 << b).filter(|b| unknown & b != 0) {
        out.push(format!("bit {bit:#x}"));
    }
    out
}

/// A Unix time as a UTC date, `2024-03-09`; empty for 0 ("never").
pub fn date(secs: i64) -> String {
    if secs <= 0 {
        return String::new();
    }
    // civil-from-days (Howard Hinnant's algorithm)
    let z = secs.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

impl World {
    /// The gang house each gang holds: the value of the Gang House Deed one of its members
    /// carries, keyed by the gang's lower-case name.
    pub fn deed_holders(&self, inventory: &Table) -> HashMap<String, i64> {
        let Some(deed) = ABILITY_NAMES.iter().position(|n| *n == "Gang House Deed") else {
            return HashMap::new();
        };
        let deed = i64::try_from(deed).unwrap_or(-1);
        let by_id = self.characters.by("id");
        let mut out = HashMap::new();
        for slot in inventory.iter() {
            let Some(&c) = by_id.get(&slot.i("character_id")) else {
                continue;
            };
            let gang = self.characters.row(c).s("gang").to_lowercase();
            if gang.is_empty() {
                continue;
            }
            let house = self
                .item_abilities_of
                .get(&slot.i("item"))
                .into_iter()
                .flatten()
                .map(|&i| self.item_abilities.row(i))
                .find(|a| a.i("ability") == deed)
                .map(|a| a.i("value"));
            if let Some(h) = house.filter(|h| *h > 0) {
                out.entry(gang).or_insert(h);
            }
        }
        out
    }

    /// A link to a character's page (`/api/characters/{id}`).
    fn gang_member_link(&self, c: R<'_>) -> Value {
        let name = format!("{} {}", c.s("firstname"), c.s("lastname"));
        json!({"t": "character", "id": c.i("id"), "name": name.trim(), "missing": false})
    }

    /// The character a gang's `leader` names, if there is one.
    fn leader_of(&self, g: R<'_>) -> Option<R<'_>> {
        self.characters
            .iter()
            .find(|c| c.s("firstname").eq_ignore_ascii_case(g.s("leader")))
    }

    /// The characters in a gang, in id order.
    fn gang_members(&self, g: R<'_>) -> Vec<R<'_>> {
        self.characters
            .iter()
            .filter(|c| c.s("gang").eq_ignore_ascii_case(g.s("name")))
            .collect()
    }

    /// `GET /api/gangs`: every gang, richest first; `q` matches a name or the leader.
    pub fn gang_list(&self, q: &HashMap<String, String>) -> Value {
        let pat = q
            .get("q")
            .map(|p| p.trim().to_lowercase())
            .filter(|p| !p.is_empty());
        self.gangs
            .iter()
            .filter(|g| {
                pat.as_ref().is_none_or(|p| {
                    g.s("name").to_lowercase().contains(p)
                        || g.s("leader").to_lowercase().contains(p)
                })
            })
            .map(|g| {
                json!({
                    "id": g.i("id"),
                    "name": g.s("name"),
                    "leader": g.s("leader"),
                    "leader_link": self.leader_of(g).map(|c| self.gang_member_link(c)),
                    "members": g.i("members"),
                    "exp": g.i("exp"),
                    "founded": date(g.i("created")),
                    "flags": flag_words(g.i("flags")),
                })
            })
            .collect()
    }

    /// `GET /api/gangs/{id}`.
    pub fn gang(&self, id: i64) -> Option<Value> {
        let g = self.gangs.iter().find(|g| g.i("id") == id)?;
        let house = self.gang_houses.get(&g.s("name").to_lowercase()).copied();
        let rooms: Vec<Value> = house
            .into_iter()
            .flat_map(|h| {
                self.db_rooms
                    .iter()
                    .filter(move |r| r.i("ganghouse") == h)
                    .map(|r| self.room_link((r.i("map"), r.i("room"))))
            })
            .collect();
        let members: Vec<Value> = self
            .gang_members(g)
            .into_iter()
            .map(|c| {
                json!({
                    "character": self.gang_member_link(c),
                    "level": c.i("level"),
                    "class": self.class_link(c.i("class")),
                    "race": self.race_link(c.i("race")),
                    "leader": c.s("firstname").eq_ignore_ascii_case(g.s("leader")),
                })
            })
            .collect();
        Some(json!({
            "id": id,
            "name": g.s("name"),
            "leader": g.s("leader"),
            "leader_link": self.leader_of(g).map(|c| self.gang_member_link(c)),
            "members_recorded": g.i("members"),
            "members": members,
            "exp": g.i("exp"),
            "overexp": g.i("overexp"),
            "overflows": g.i("overflows"),
            "founded": date(g.i("created")),
            "flags": flag_words(g.i("flags")),
            "house": house.map(|h| json!({"number": h, "name": named(GANG_HOUSES, h), "rooms": rooms})),
            "raw": g.raw(),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_utc_calendar_days() {
        assert_eq!(date(0), "");
        assert_eq!(date(86_399), "1970-01-01");
        assert_eq!(date(951_782_400), "2000-02-29");
        assert_eq!(date(1_709_942_400), "2024-03-09");
    }

    #[test]
    fn flags_are_words() {
        assert!(flag_words(0).is_empty());
        assert_eq!(
            flag_words(0b0101),
            ["disbanded", "hidden from the top gangs list"]
        );
        assert_eq!(flag_words(0x40), ["bit 0x40"]);
    }
}
