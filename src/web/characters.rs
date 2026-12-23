//! The Characters tab: the list, and each character's sheet, progress, gear, magic, money,
//! social facts and place.
//!
//! What is never sent: the suicide password (`suicpw`), and the account's password hash and
//! email (the account table isn't read at all).

use std::collections::HashMap;

use serde_json::{Value, json};
use silvermere_rules::evil::legal_level;
use silvermere_types::names::{
    ABILITY_NAMES, EYE_COLOURS, HAIR_COLOURS, HAIR_LENGTHS, MAGERY_TYPES, WORN_LOCATIONS,
};

use super::raw::R;
use super::views::SPELL_ABILITIES;
use super::world::World;
use crate::characters::full_name;
use crate::lookup::named;
use crate::progression::exp_to_next;
use crate::wealth::{Purse, summary};

/// The `sex` column holds `'M'` or `'F'` as a byte.
fn sex(code: i64) -> Option<&'static str> {
    match u8::try_from(code).ok()? {
        b'M' | b'm' => Some("Male"),
        b'F' | b'f' => Some("Female"),
        _ => None,
    }
}

/// Minutes as "3d 4h 5m".
fn minutes(m: i64) -> String {
    let (d, h, m) = (m / 1440, m / 60 % 24, m % 60);
    match (d, h) {
        (0, 0) => format!("{m}m"),
        (0, _) => format!("{h}h {m}m"),
        _ => format!("{d}d {h}h {m}m"),
    }
}

/// A date, Unix seconds, or `null` for "never" (0).
fn date(secs: i64) -> Value {
    if secs > 0 { json!(secs) } else { Value::Null }
}

fn purse(c: R<'_>) -> Purse {
    Purse {
        copper: c.i("copper"),
        silver: c.i("silver"),
        gold: c.i("gold"),
        platinum: c.i("platinum"),
        runic: c.i("runic"),
    }
}

/// A character's experience: the two columns put together.
fn experience(c: R<'_>) -> u64 {
    u64::from(u32::try_from(c.i("expbil").max(0)).unwrap_or(0)) * 1_000_000_000
        + u64::from(u32::try_from(c.i("exprem").max(0)).unwrap_or(0))
}

impl World {
    pub fn character_link(&self, id: i64) -> Value {
        let name = self.character_row(id).map(|c| display_name(c));
        let missing = name.is_none();
        json!({"t": "character", "id": id,
               "name": name.unwrap_or_else(|| format!("#{id} (missing)")), "missing": missing})
    }

    fn character_row(&self, id: i64) -> Option<R<'_>> {
        self.character_rows
            .ix
            .get(&id)
            .map(|&i| self.characters.row(i))
    }

    /// A gang by its name (as a character names it), case ignored.
    pub fn gang_link(&self, name: &str) -> Value {
        if name.trim().is_empty() {
            return Value::Null;
        }
        match self.gangs.iter().find(|g| {
            g.s("name").eq_ignore_ascii_case(name) || g.s("key").eq_ignore_ascii_case(name)
        }) {
            Some(g) => json!({"t": "gang", "id": g.i("id"), "name": g.s("name"), "missing": false}),
            None => json!({"t": "gang", "id": 0, "name": name, "missing": true}),
        }
    }

    /// Rows of an item list (`item`, `uses`), each with the item as a link.
    fn character_items(&self, table: &super::raw::Table, rows: Option<&Vec<usize>>) -> Value {
        rows.into_iter()
            .flatten()
            .map(|&i| table.row(i))
            .filter(|r| r.i("item") != 0)
            .map(|r| json!({"item": self.item_link(r.i("item")), "uses": r.i("uses")}))
            .collect()
    }

    /// `GET /api/characters`: `q` keeps names that hold it, `class` and `race` one number.
    pub fn character_list(&self, q: &HashMap<String, String>) -> Value {
        let num = |k: &str| q.get(k).and_then(|t| t.trim().parse::<i64>().ok());
        let (class, race) = (num("class"), num("race"));
        let pat = q
            .get("q")
            .map(|p| p.trim().to_lowercase())
            .filter(|p| !p.is_empty());
        self.characters
            .iter()
            .filter(|c| class.is_none_or(|n| c.i("class") == n))
            .filter(|c| race.is_none_or(|n| c.i("race") == n))
            .filter(|c| {
                pat.as_ref()
                    .is_none_or(|p| display_name(*c).to_lowercase().contains(p))
            })
            .map(|c| {
                let place = (c.i("map"), c.i("room"));
                json!({
                    "id": c.i("id"),
                    "name": display_name(c),
                    "race": self.race_link(c.i("race")),
                    "class": self.class_link(c.i("class")),
                    "level": c.i("level"),
                    "exp": experience(c),
                    "room": self.room_link(place),
                    "last_on": c.i("lastdate"),
                    "gang": self.gang_link(c.s("gang")),
                })
            })
            .collect()
    }

    /// `GET /api/characters/{id}`.
    pub fn character(&self, id: i64) -> Option<Value> {
        let c = self.character_row(id)?;
        let class = self
            .class_ix
            .get(&c.i("class"))
            .map(|&i| self.classes.row(i));
        let race = self.race_ix.get(&c.i("race")).map(|&i| self.races.row(i));
        let level = c.i("level");
        let have = experience(c);
        // as the character sheet works it out: the race's and class's percentages added
        let (need, to_next) = match (class, race) {
            (Some(cl), Some(ra)) => (
                Some(have + exp_to_next(level, cl.i("exp") + ra.i("exp"), have)),
                Some(exp_to_next(level, cl.i("exp") + ra.i("exp"), have)),
            ),
            _ => (None, None),
        };
        let rows = &self.character_rows;
        let kai = class.is_some_and(|cl| named(MAGERY_TYPES, cl.i("magery")) == "Kai");
        let stat = |name: &str, base: &str, now: &str| json!({"stat": name, "base": c.i(base), "now": c.i(now)});
        let skills: Vec<Value> = [
            ("Perception", "perception"),
            ("Stealth", "stealth"),
            ("Thievery", "thievery"),
            ("Traps", "traps"),
            ("Disarm", "disarm"),
            ("Picklocks", "picklocks"),
            ("Tracking", "tracking"),
            ("Martial arts", "martial"),
            ("Spellcasting", "spellcast"),
        ]
        .iter()
        .map(|(n, col)| json!({"skill": n, "value": c.i(col)}))
        .collect();
        let worn: Vec<Value> = rows
            .worn
            .get(&id)
            .into_iter()
            .flatten()
            .map(|&i| self.character_worn.row(i))
            .filter(|r| r.i("item") != 0)
            .map(|r| {
                json!({"slot": named(WORN_LOCATIONS, r.i("slot")),
                       "item": self.item_link(r.i("item")), "uses": r.i("uses")})
            })
            .collect();
        let spells_cast: Vec<Value> = rows
            .spells_cast
            .get(&id)
            .into_iter()
            .flatten()
            .map(|&i| self.character_spells_cast.row(i))
            .filter(|r| r.i("spell") != 0)
            .map(|r| {
                json!({"spell": self.spell_link(r.i("spell")),
                       "value": r.i("value"), "rounds": r.i("rounds")})
            })
            .collect();
        let spellbook: Vec<Value> = rows
            .spellbook
            .get(&id)
            .into_iter()
            .flatten()
            .map(|&i| self.character_spellbook.row(i).i("spell"))
            .filter(|&n| n != 0)
            .map(|n| self.spell_link(n))
            .collect();
        let abilities: Vec<Value> = rows
            .abilities
            .get(&id)
            .into_iter()
            .flatten()
            .map(|&i| self.character_abilities.row(i))
            .filter(|r| r.i("ability") != 0)
            .map(|r| {
                let name = named(ABILITY_NAMES, r.i("ability"));
                let spell = SPELL_ABILITIES
                    .contains(&name.as_str())
                    .then(|| self.spell_link(r.i("value")));
                json!({"name": name, "value": r.i("value"), "spell": spell})
            })
            .collect();
        let account = c.i("account_id");
        let banks: Vec<Value> = rows
            .banks
            .get(&account)
            .into_iter()
            .flatten()
            .map(|&i| self.bank_books.row(i))
            .map(|b| {
                json!({"bank": self.shop_link(b.i("bank")),
                       "balance": summary(i128::from(b.i("balance"))),
                       "loan": (b.i("loan") != 0).then(|| summary(i128::from(b.i("loan"))))})
            })
            .collect();
        let description = rows
            .descriptions
            .get(&account)
            .map(|&i| self.character_descriptions.row(i))
            .filter(|d| !d.s("text").trim().is_empty())
            .map(|d| {
                json!({"text": super::ansi::render(d.s("text")),
                       "approved": d.i("approved") != 0, "updated": d.i("updated")})
            });
        let registry = self
            .character_registries
            .iter()
            .find(|r| r.s("firstname").eq_ignore_ascii_case(c.s("firstname")))
            .map(|r| {
                let lines: Vec<&str> = (0..10)
                    .map(|n| r.s(&format!("line{n}")))
                    .filter(|l| !l.trim().is_empty())
                    .collect();
                json!({"age": r.i("age"),
                       "lines": super::ansi::render(&lines.join("\n")),
                       "has_lines": !lines.is_empty(),
                       "updated": r.i("updated")})
            });
        let trail: Vec<Value> = rows
            .trail
            .get(&id)
            .into_iter()
            .flatten()
            .map(|&i| self.character_trail.row(i))
            .filter(|r| r.i("map") != 0 || r.i("room") != 0)
            .map(|r| self.room_link((r.i("map"), r.i("room"))))
            .collect();
        let evil = c.i("evil");
        let mut raw = c.raw();
        if let Value::Object(m) = &mut raw {
            m.remove("suicpw");
        }
        Some(json!({
            "id": id,
            "name": display_name(c),
            "first": c.s("firstname"),
            "last": c.s("lastname"),
            "title": super::ansi::render(c.s("title")),
            "title_text": c.s("title"),
            "sex": sex(c.i("sex")),
            "race": self.race_link(c.i("race")),
            "class": self.class_link(c.i("class")),
            "level": level,
            "sheet": {
                "stats": [
                    stat("Strength", "basstr", "str"),
                    stat("Agility", "basagi", "agi"),
                    stat("Health", "bashea", "hea"),
                    stat("Intellect", "basint", "intel"),
                    stat("Willpower", "baswil", "wil"),
                    stat("Charm", "bascha", "cha"),
                ],
                "hp": [c.i("hp"), c.i("maxhp")],
                "mana_label": if kai { "Kai" } else { "Mana" },
                "mana": (c.i("maxmana") != 0).then(|| json!([c.i("mana"), c.i("maxmana")])),
                "energy": [c.i("energy"), c.i("maxenergy")],
                "mr": [c.i("mr"), c.i("maxmr")],
                "weight": [c.i("wgt"), c.i("maxwgt")],
                "encumbrance": c.i("encumpct"),
                "ac_bonus": c.i("acbonus"),
                "dr_bonus": c.i("drbonus"),
                "skills": skills,
            },
            "progress": {
                "exp": have,
                "exp_needed": need,
                "exp_to_next": to_next,
                "lives": c.i("lives"),
                "cp": c.i("cp"),
                "total_cp": c.i("totalcp"),
                "played": minutes(c.i("lifemins")),
                "last_on": date(c.i("lastdate")),
                "last_death": date(c.i("deathdate")),
            },
            "equipment": {
                "worn": worn,
                "weapon": self.item_link(c.i("weapon")),
                "inventory": self.character_items(&self.character_inventory, rows.inventory.get(&id)),
                "keys": self.character_items(&self.character_keys, rows.keys.get(&id)),
            },
            "magic": {
                "spellbook": spellbook,
                "in_effect": spells_cast,
                "abilities": abilities,
            },
            "money": {
                "carried": summary(purse(c).copper_value()),
                "coins": {
                    "copper": c.i("copper"), "silver": c.i("silver"), "gold": c.i("gold"),
                    "platinum": c.i("platinum"), "runic": c.i("runic"),
                },
                "banks": banks,
            },
            "social": {
                "gang": self.gang_link(c.s("gang")),
                "hair": format!(
                    "{} {} hair",
                    named(HAIR_LENGTHS, c.i("hairlen")),
                    named(HAIR_COLOURS, c.i("haircol"))
                ),
                "eyes": format!("{} eyes", named(EYE_COLOURS, c.i("eyecol"))),
                "evil": evil,
                "alignment": legal_level(i16::try_from(evil).unwrap_or(0)).name(),
                "description": description,
                "registry": registry,
            },
            "location": {
                "room": self.room_link((c.i("map"), c.i("room"))),
                "trail": trail,
            },
            "raw": raw,
        }))
    }
}

fn display_name(c: R<'_>) -> String {
    full_name(c.s("firstname"), c.s("lastname"))
}
