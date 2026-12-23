//! The JSON the page shows: list rows and detail views, with every code put into words and
//! every reference made a link (`{"t": "item", "id": 191, "name": "…"}`).

use std::collections::HashMap;

use serde_json::{Value, json};
use silvermere_rules::economy::{amount_to_copper, buy_price, sell_price};
use silvermere_types::enums::Currency;
use silvermere_types::names::{
    ABILITY_NAMES, ALIGNMENTS, ARMOUR_TYPES, CURRENCY_NAMES, FOLLOW_TYPES, MAGERY_TYPES,
    MONSTER_TYPES, RESIST_TYPES, ROOM_TYPES, SPELL_TARGETS, SPELL_TYPES, STAT_NAMES,
    WEAPON_CLASSES, WEAPON_TYPES, WORN_LOCATIONS,
};

use super::mudset::Ref;
use super::raw::R;
use super::world::{Carry, Key, Owner, Room, Thing, World};
use crate::items::{CATEGORIES, CHARM};
use crate::lookup::named;
use crate::progression::{TABLE_LEVELS, exp_table};
use crate::wealth::{Purse, summary};

/// Abilities whose value is a spell number.
pub(super) const SPELL_ABILITIES: &[&str] = &[
    "Link to Spell",
    "One Time Cast",
    "Remove spell",
    "Spell Immunity",
    "Cast on ending",
    "Terminate Spell",
    "Give Spell (temporarily)",
];

/// The item type of a weapon and of armour.
const ITEM_ARMOUR: i64 = 0;
const ITEM_WEAPON: i64 = 1;

/// The shop type of a gang shop.
const SHOP_GANG: i64 = 11;

/// `ABL_MINLEVEL`: the level an item asks of its user.
const ABILITY_MIN_LEVEL: i64 = 135;

/// The shop type of a trainer.
const SHOP_TRAINING: i64 = 8;

fn missing(n: i64) -> String {
    format!("#{n} (missing)")
}

/// The words of a list filter value, lower case, for matching.
fn matches(name: &str, q: Option<&str>) -> bool {
    q.is_none_or(|q| {
        let q = q.trim().to_lowercase();
        q.is_empty() || name.to_lowercase().contains(&q)
    })
}

impl World {
    fn link(&self, t: &str, id: i64, name: Option<String>) -> Value {
        if id == 0 {
            return Value::Null;
        }
        let missing_ = name.is_none();
        json!({"t": t, "id": id, "name": name.unwrap_or_else(|| missing(id)), "missing": missing_})
    }

    pub fn item_link(&self, n: i64) -> Value {
        self.link("item", n, self.name_in(&self.items, &self.item_ix, n))
    }
    pub fn monster_link(&self, n: i64) -> Value {
        self.link(
            "monster",
            n,
            self.name_in(&self.monsters, &self.monster_ix, n),
        )
    }
    pub fn spell_link(&self, n: i64) -> Value {
        self.link("spell", n, self.name_in(&self.spells, &self.spell_ix, n))
    }
    pub fn class_link(&self, n: i64) -> Value {
        self.link("class", n, self.name_in(&self.classes, &self.class_ix, n))
    }
    pub fn race_link(&self, n: i64) -> Value {
        self.link("race", n, self.name_in(&self.races, &self.race_ix, n))
    }
    pub fn shop_link(&self, n: i64) -> Value {
        self.link("shop", n, self.name_in(&self.shops, &self.shop_ix, n))
    }
    pub fn room_link(&self, (map, room): Key) -> Value {
        let name = self
            .room_ix
            .get(&(map, room))
            .map(|&i| self.rooms[i].name.clone());
        let missing_ = name.is_none();
        json!({"t": "room", "map": map, "room": room,
               "name": name.unwrap_or_else(|| format!("{map}/{room} (missing)")),
               "missing": missing_})
    }

    fn ref_link(&self, r: Ref) -> Value {
        match r {
            Ref::Item(n) => self.item_link(n),
            Ref::Spell(n) => self.spell_link(n),
            Ref::Class(n) => self.class_link(n),
            Ref::Race(n) => self.race_link(n),
            Ref::Room(m, r) => self.room_link((m, r)),
        }
    }

    /// An ability list: name, value, and the spell when the value is one.
    fn abilities(&self, table: &super::raw::Table, rows: Option<&Vec<usize>>) -> Value {
        rows.into_iter()
            .flatten()
            .map(|&i| table.row(i))
            .filter(|r| r.i("ability") != 0)
            .map(|r| {
                let name = named(ABILITY_NAMES, r.i("ability"));
                let spell = SPELL_ABILITIES
                    .contains(&name.as_str())
                    .then(|| self.spell_link(r.i("value")));
                json!({"name": name, "value": r.i("value"), "spell": spell})
            })
            .collect()
    }

    fn message_json(&self, n: i64) -> Value {
        match self.message(n) {
            Some([a, b, c]) => json!({"number": n, "actor": a, "target": b, "room": c}),
            None if n == 0 => Value::Null,
            None => json!({"number": n, "missing": true}),
        }
    }

    fn text_json(&self, n: i64) -> Value {
        if n == 0 {
            return Value::Null;
        }
        json!({"number": n, "text": self.text(n)})
    }

    // ----------------------------------------------------------------------- items

    fn cost_copper(r: R<'_>) -> u64 {
        u64::from(amount_to_copper(
            u32::try_from(r.i("cost").max(0)).unwrap_or(u32::MAX),
            currency(r),
        ))
    }

    /// The level an item asks of its user: its `MinLevel` ability, 0 for none.
    fn min_level(&self, item: i64) -> i64 {
        self.item_abilities_of
            .get(&item)
            .into_iter()
            .flatten()
            .map(|&i| self.item_abilities.row(i))
            .filter(|a| a.i("ability") == ABILITY_MIN_LEVEL)
            .map(|a| a.i("value"))
            .max()
            .unwrap_or(0)
    }

    /// `GET /api/items`.
    pub fn item_list(&self, q: &HashMap<String, String>) -> Value {
        let ty = q.get("type").and_then(|t| t.parse::<i64>().ok());
        let worn = q.get("worn").and_then(|t| t.parse::<i64>().ok());
        // The weapon type, for weapons only.
        let wpn = q
            .get("wpn")
            .and_then(|t| t.parse::<i64>().ok())
            .filter(|_| ty == Some(ITEM_WEAPON));
        let limited = q.get("limited").is_some_and(|v| v == "1");
        // The minimum level, a range: no requirement counts as level 0.
        let level = |k: &str| q.get(k).and_then(|t| t.trim().parse::<i64>().ok());
        let (lvmin, lvmax) = (level("lvmin"), level("lvmax"));
        let rows: Vec<Value> = self
            .items
            .iter()
            .filter(|r| ty.is_none_or(|t| r.i("item_type") == t))
            .filter(|r| worn.is_none_or(|w| r.i("worn") == w))
            .filter(|r| wpn.is_none_or(|w| r.i("wpntype") == w))
            .filter(|r| !limited || r.i("limit_copies") > 0)
            .filter(|r| {
                let lvl = self.min_level(r.i("number"));
                lvmin.is_none_or(|m| lvl >= m) && lvmax.is_none_or(|m| lvl <= m)
            })
            .filter(|r| matches(r.s("name"), q.get("q").map(String::as_str)))
            .map(|r| {
                let weapon = r.i("item_type") == ITEM_WEAPON;
                let lvl = self.min_level(r.i("number"));
                json!({
                    "id": r.i("number"),
                    "name": r.s("name"),
                    "lvl": lvl,
                    "lvl_text": if lvl > 0 { lvl.to_string() } else { String::new() },
                    "type": named(CATEGORIES, r.i("item_type")),
                    "worn": (r.i("worn") != 0).then(|| named(WORN_LOCATIONS, r.i("worn"))),
                    "dmg": weapon.then(|| format!("{}-{}", r.i("mindmg"), r.i("maxdmg"))),
                    "speed": weapon.then(|| r.i("speed")),
                    "wpn": weapon.then(|| named(WEAPON_TYPES, r.i("wpntype"))),
                    "ac": r.i("ac"),
                    "dr": r.i("dr"),
                    "weight": r.i("weight"),
                    "cost": summary(i128::from(Self::cost_copper(r))),
                    "cost_copper": Self::cost_copper(r),
                    "limit": r.i("limit_copies"),
                })
            })
            .collect();
        json!(rows)
    }

    /// `GET /api/items/{n}`.
    pub fn item(&self, n: i64) -> Option<Value> {
        let r = self.items.row(*self.item_ix.get(&n)?);
        let ty = r.i("item_type");
        let lines = |cols: &[&str]| -> Vec<String> {
            cols.iter()
                .map(|c| r.s(c).trim_end().to_string())
                .filter(|l| !l.trim().is_empty())
                .collect()
        };
        let list = |rows: Option<&Vec<usize>>,
                    t: &super::raw::Table,
                    col: &str,
                    f: &dyn Fn(i64) -> Value|
         -> Vec<Value> {
            rows.into_iter()
                .flatten()
                .map(|&i| t.row(i).i(col))
                .filter(|&v| v != 0)
                .map(f)
                .collect()
        };
        let purse = Purse {
            copper: r.i("cash_copper"),
            silver: r.i("cash_silver"),
            gold: r.i("cash_gold"),
            platinum: r.i("cash_platinum"),
            runic: r.i("cash_runic"),
        };
        let cost = Self::cost_copper(r);
        let flags: Vec<&str> = [
            ("gettable", "can be picked up", true),
            ("nodrop", "can't be dropped", false),
            ("retain", "kept when charges run out", false),
            ("robable", "can be stolen", false),
            ("destroy", "destroyed on death", false),
        ]
        .iter()
        .filter(|(c, _, _)| r.i(c) != 0)
        .map(|(_, words, _)| *words)
        .collect();
        Some(json!({
            "id": n,
            "name": r.s("name"),
            "type": named(CATEGORIES, ty),
            "type_code": ty,
            "worn": (r.i("worn") != 0).then(|| named(WORN_LOCATIONS, r.i("worn"))),
            "weapon": (ty == ITEM_WEAPON).then(|| json!({
                "type": named(WEAPON_TYPES, r.i("wpntype")),
                "min": r.i("mindmg"), "max": r.i("maxdmg"),
                "speed": r.i("speed"), "accuracy": r.i("accuracy"), "strength": r.i("strreq"),
                "hit": self.message_json(r.i("hitmsg")),
                "miss": self.message_json(r.i("missmsg")),
            })),
            "armour": (ty == ITEM_ARMOUR).then(|| json!({
                "type": named(ARMOUR_TYPES, r.i("armtype")),
                "strength": r.i("strreq"),
            })),
            "ac": r.i("ac"),
            "dr": r.i("dr"),
            "accuracy": r.i("accuracy"),
            "weight": r.i("weight"),
            "charges": r.i("charges"),
            "energy": r.i("energy"),
            "detect": r.i("level"),
            "cost": {
                "amount": r.i("cost"),
                "currency": named(CURRENCY_NAMES, r.i("currency")),
                "value": summary(i128::from(cost)),
                "shop_pays": summary(i128::from(sell_price(cost_u16(r), currency(r), CHARM))),
            },
            "flags": flags,
            "abilities": self.abilities(&self.item_abilities, self.item_abilities_of.get(&n)),
            "classes": list(self.item_classes_of.get(&n), &self.item_classes, "class", &|c| self.class_link(c)),
            "races": list(self.item_races_of.get(&n), &self.item_races, "race", &|c| self.race_link(c)),
            "negates": list(self.item_negates_of.get(&n), &self.item_negates, "spell", &|c| self.spell_link(c)),
            "description": lines(&["desc0", "desc1", "desc2", "desc3", "desc4", "desc5"]),
            "hidden": lines(&["hiddesc0", "hiddesc1", "hiddesc2"]),
            "text": self.text_json(r.i("textnum")),
            "destroy_message": self.message_json(r.i("destroymsg")),
            "cash": (purse.copper_value() > 0).then(|| summary(purse.copper_value())),
            "limit": r.i("limit_copies"),
            "active": r.i("active"),
            "where": {
                "shops": self.item_shops(r),
                "drops": self.item_drops(n),
                "placed": self.rooms_json(self.xref.item_placed.get(&n)),
                "floor": self.item_floor(n),
                "exits": self.exits_json(self.xref.item_exits.get(&n)),
                "owners": self.item_owners(n),
            },
            "raw": r.raw(),
        }))
    }

    fn item_shops(&self, item: R<'_>) -> Value {
        self.xref
            .item_shops
            .get(&item.i("number"))
            .into_iter()
            .flatten()
            .map(|&i| {
                let si = self.shop_items.row(i);
                let shop = si.i("shop");
                let s = self.shop_ix.get(&shop).map(|&s| self.shops.row(s));
                let markup = s.map_or(0, |s| s.i("markup"));
                // A gang shop prices each slot in the slot's own currency (`regennum`).
                let cur = if s.is_some_and(|s| s.i("shop_type") == SHOP_GANG) {
                    Currency::from_code(u16::try_from(si.i("regennum").max(0)).unwrap_or(5))
                } else {
                    currency(item)
                };
                let price = buy_price(
                    cost_u16(item),
                    cur,
                    u16::try_from(markup.max(0)).unwrap_or(u16::MAX),
                    CHARM,
                );
                json!({
                    "shop": self.shop_link(shop),
                    "rooms": self.rooms_json(self.xref.shop_rooms.get(&shop)),
                    "price": summary(i128::from(price)),
                    "max": si.i("maxqty"),
                    "stock": self.stock.get(&(shop, si.i("slot"))),
                })
            })
            .collect()
    }

    fn item_drops(&self, n: i64) -> Value {
        self.xref
            .item_drops
            .get(&n)
            .into_iter()
            .flatten()
            .map(|&(m, how)| {
                let (how, pct) = match how {
                    Carry::Slot(p) => ("carried", Some(p)),
                    Carry::Weapon => ("weapon", None),
                    Carry::Worn => ("worn", None),
                };
                json!({"monster": self.monster_link(m), "how": how, "pct": pct})
            })
            .collect()
    }

    fn item_floor(&self, n: i64) -> Value {
        self.xref
            .item_floor
            .get(&n)
            .into_iter()
            .flatten()
            .filter_map(|&i| {
                let f = self.room_floor.row(i);
                let key = *self.room_id.get(&f.i("room_id"))?;
                Some(json!({
                    "room": self.room_link(key),
                    "hidden": f.i("hidden") != 0,
                    "count": 1 + f.i("count").max(0),
                }))
            })
            .collect()
    }

    fn item_owners(&self, n: i64) -> Value {
        self.item_owners_of
            .get(&n)
            .into_iter()
            .flatten()
            .map(|&i| {
                let o = self.item_ownership.row(i);
                match o.i("owntype") {
                    0 => json!({"kind": "room", "room": self.room_link((o.i("mapnum"), o.i("roomnum")))}),
                    1 => {
                        let who = o.s("userid");
                        let found = self
                            .characters
                            .iter()
                            .find(|c| c.s("userid").eq_ignore_ascii_case(who));
                        let name = found
                            .map(|c| format!("{} {}", c.s("firstname"), c.s("lastname")).trim().to_string());
                        json!({"kind": "character", "name": name.unwrap_or_else(|| who.to_string()),
                               "character": found.map(|c| self.character_link(c.i("id")))})
                    }
                    2 => {
                        let a = o.i("monnum");
                        let known = self
                            .active_monsters
                            .iter()
                            .find(|m| m.i("number") == a)
                            .map(|m| m.i("knownnum"));
                        json!({"kind": "monster", "active": a,
                               "monster": known.map(|k| self.monster_link(k))})
                    }
                    _ => json!({"kind": "unknown"}),
                }
            })
            .collect()
    }

    fn rooms_json(&self, keys: Option<&Vec<Key>>) -> Value {
        keys.into_iter()
            .flatten()
            .map(|&k| self.room_link(k))
            .collect()
    }

    fn exits_json(&self, exits: Option<&Vec<(Key, &'static str)>>) -> Value {
        exits
            .into_iter()
            .flatten()
            .map(|&(k, dir)| json!({"room": self.room_link(k), "dir": dir}))
            .collect()
    }

    // -------------------------------------------------------------------- monsters

    /// `GET /api/monsters`.
    pub fn monster_list(&self, q: &HashMap<String, String>) -> Value {
        let ty = q.get("type").and_then(|t| t.parse::<i64>().ok());
        let align = q.get("align").and_then(|t| t.parse::<i64>().ok());
        let undead = q.get("undead").is_some_and(|v| v == "1");
        let lair = q.get("lair").is_some_and(|v| v == "1");
        let orphan = q.get("orphan").is_some_and(|v| v == "1");
        let rows: Vec<Value> = self
            .monsters
            .iter()
            .filter(|r| ty.is_none_or(|t| r.i("montype") == t))
            .filter(|r| align.is_none_or(|a| r.i("alignment") == a))
            .filter(|r| !undead || r.i("undead") != 0)
            .filter(|r| !lair || self.xref.monster_lairs.contains_key(&r.i("number")))
            .filter(|r| !orphan || !self.xref.monsters_used.contains(&r.i("number")))
            .filter(|r| matches(r.s("name"), q.get("q").map(String::as_str)))
            .map(|r| {
                json!({
                    "id": r.i("number"),
                    "name": r.s("name"),
                    "xp": kill_xp(r),
                    "hp": r.i("maxhp"),
                    "ac": r.i("ac"),
                    "dr": r.i("dr"),
                    "type": named(MONSTER_TYPES, r.i("montype")),
                    "align": named(ALIGNMENTS, r.i("alignment")),
                })
            })
            .collect();
        json!(rows)
    }

    /// What summons monster `n`: "Summon Creature" abilities and scripts.
    fn summoners(&self, n: i64) -> Vec<Value> {
        use super::world::ABILITY_SUMMON;
        let mut out: Vec<Value> = Vec::new();
        let tables: [(&super::raw::Table, &str); 3] = [
            (&self.item_abilities, "item"),
            (&self.monster_abilities, "monster"),
            (&self.spell_abilities, "spell"),
        ];
        for (table, col) in tables {
            for a in table
                .iter()
                .filter(|a| a.i("ability") == ABILITY_SUMMON && a.i("value") == n)
            {
                let link = match col {
                    "item" => self.item_link(a.i(col)),
                    "monster" => self.monster_link(a.i(col)),
                    _ => self.spell_link(a.i(col)),
                };
                out.push(json!({"link": link, "how": "Summon Creature"}));
            }
        }
        for (owner, how) in self
            .xref
            .scripts
            .get(&(Thing::Monster, n))
            .into_iter()
            .flatten()
        {
            let link = match *owner {
                Owner::Room(key) => self.room_link(key),
                Owner::Item(i) => self.item_link(i),
                Owner::Monster(m) => self.monster_link(m),
                Owner::Spell(s) => self.spell_link(s),
            };
            out.push(json!({"link": link, "how": how}));
        }
        out
    }

    /// `GET /api/monsters/{n}`.
    pub fn monster(&self, n: i64) -> Option<Value> {
        let r = self.monsters.row(*self.monster_ix.get(&n)?);
        let purse = Purse {
            copper: r.i("cash_copper"),
            silver: r.i("cash_silver"),
            gold: r.i("cash_gold"),
            platinum: r.i("cash_platinum"),
            runic: r.i("cash_runic"),
        };
        let attacks: Vec<Value> = self
            .monster_attacks_of
            .get(&n)
            .into_iter()
            .flatten()
            .map(|&i| self.monster_attacks.row(i))
            .filter(|a| {
                a.i("kind") != 0
                    && !(a.i("accuracy") == 0
                        && a.i("pct") == 0
                        && a.i("min") == 0
                        && a.i("max") == 0)
            })
            .map(|a| match a.i("kind") {
                2 => json!({"kind": "spell", "spell": self.spell_link(a.i("accuracy")),
                            "cast_pct": a.i("min"), "level": a.i("max"), "pct": a.i("pct")}),
                3 => json!({"kind": "rob", "accuracy": a.i("accuracy"), "pct": a.i("pct")}),
                _ => json!({"kind": "hit", "min": a.i("min"), "max": a.i("max"),
                            "accuracy": a.i("accuracy"), "energy": a.i("energy"), "pct": a.i("pct"),
                            "hit_spell": self.spell_link(a.i("hitspell")),
                            "hit": self.message_json(a.i("hitmsg")),
                            "dodge": self.message_json(a.i("defmsg")),
                            "miss": self.message_json(a.i("missmsg"))}),
            })
            .collect();
        let carried: Vec<Value> = self
            .monster_items_of
            .get(&n)
            .into_iter()
            .flatten()
            .map(|&i| self.monster_items.row(i))
            .filter(|c| c.i("item") != 0)
            .map(|c| json!({"item": self.item_link(c.i("item")), "pct": c.i("pct"), "uses": c.i("uses")}))
            .collect();
        let casts: Vec<Value> = self
            .monster_spells_of
            .get(&n)
            .into_iter()
            .flatten()
            .map(|&i| self.monster_spells.row(i))
            .filter(|c| c.i("spell") != 0)
            .map(|c| json!({"spell": self.spell_link(c.i("spell")), "pct": c.i("pct"), "level": c.i("level")}))
            .collect();
        let script_casts: Vec<Value> = self
            .web_casts
            .iter()
            .filter(|c| c.i("monster") == n && self.spell_ix.contains_key(&c.i("spell")))
            .map(|c| json!({"spell": self.spell_link(c.i("spell")), "when": c.s("cast_when")}))
            .collect();
        let state = self
            .monster_state_ix
            .get(&n)
            .map(|&i| self.monster_state.row(i));
        let alive: Vec<Value> = self
            .xref
            .active_of
            .get(&n)
            .into_iter()
            .flatten()
            .map(|&i| self.active_monsters.row(i))
            .map(|a| json!({"room": self.room_link((a.i("map"), a.i("room"))), "hp": a.i("hp"), "maxhp": a.i("maxhp")}))
            .collect();
        let desc: Vec<String> = ["desc0", "desc1", "desc2", "desc3"]
            .iter()
            .map(|c| r.s(c).trim_end().to_string())
            .filter(|l| !l.trim().is_empty())
            .collect();
        Some(json!({
            "id": n,
            "name": r.s("name"),
            "type": named(MONSTER_TYPES, r.i("montype")),
            "xp": kill_xp(r),
            "exp": r.i("exp"),
            "level": r.i("level"),
            "hp": r.i("maxhp"),
            "hp_regen": r.i("hpregen"),
            "energy": r.i("energy"),
            "ac": r.i("ac"),
            "dr": r.i("dr"),
            "mr": r.i("magicres"),
            "bs_defense": r.i("bsdefense"),
            "align": named(ALIGNMENTS, r.i("alignment")),
            "undead": r.i("undead") != 0,
            "gender": named(&["It", "He", "She"], r.i("gender")),
            "follow_pct": r.i("followpct"),
            "role": named(FOLLOW_TYPES, r.i("grouprole")),
            "max_follow": r.i("maxfollow"),
            "genindex": r.i("genindex"),
            "max_alive": r.i("maxalive"),
            "regen_hours": r.i("regenhrs"),
            "charm_level": r.i("charmlvl"),
            "charm_res": r.i("charmres"),
            "weapon": self.item_link(r.i("weapon")),
            "worn": self.item_link(r.i("wornitem")),
            "cash": summary(purse.copper_value()),
            "death_spell": self.spell_link(r.i("deathspell")),
            "create_spell": self.spell_link(r.i("createspell")),
            "attacks": attacks,
            "carried": carried,
            "casts": casts,
            "script_casts": script_casts,
            "abilities": self.abilities(&self.monster_abilities, self.monster_abilities_of.get(&n)),
            "description": desc,
            "talk": self.text_json(r.i("talktext")),
            "random": self.text_json(r.i("randtext")),
            "arrive": self.message_json(r.i("arrivemsg")),
            "death": self.message_json(r.i("deathmsg")),
            "lairs": self.rooms_json(self.xref.monster_lairs.get(&n)),
            "npc_of": self.rooms_json(self.xref.monster_npc.get(&n)),
            "summoned": self.summoners(n),
            "orphan": !self.xref.monsters_used.contains(&n),
            "alive": state.map(|s| s.i("curalive")),
            "killed_at": state.map(|s| s.i("killed_at")).filter(|&k| k != 0),
            "active": alive,
            "raw": r.raw(),
        }))
    }

    // ----------------------------------------------------------------------- rooms

    /// `GET /api/maps`: each map's number, room count, commonest room name, and the
    /// name a pack gives it, if one does.
    pub fn map_list(&self) -> Value {
        self.maps
            .iter()
            .map(|(&map, rooms)| {
                let mut counts: HashMap<&str, usize> = HashMap::new();
                for &i in rooms {
                    *counts.entry(self.rooms[i].name.as_str()).or_default() += 1;
                }
                let common = counts
                    .into_iter()
                    .max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(a.0)))
                    .map(|(n, _)| n);
                let named = self.web_maps.iter().find(|r| r.i("map") == map);
                json!({"map": map, "rooms": rooms.len(), "common": common,
                       "name": named.map(|r| r.s("name"))})
            })
            .collect()
    }

    /// `GET /api/maps/{map}/rooms`.
    pub fn map_rooms(&self, map: i64, q: &HashMap<String, String>) -> Option<Value> {
        let rooms = self.maps.get(&map)?;
        let pat = q.get("q").map(String::as_str);
        Some(
            rooms
                .iter()
                .map(|&i| &self.rooms[i])
                .filter(|r| {
                    pat.is_none_or(|p| p.trim() == r.room.to_string()) || matches(&r.name, pat)
                })
                .map(|r| {
                    json!({
                        "room": r.room,
                        "name": r.name,
                        "lair": r.lair.is_some(),
                        "npc": (r.npc != 0).then(|| self.monster_link(r.npc)),
                        "shop": r.shop != 0,
                    })
                })
                .collect(),
        )
    }

    /// `GET /api/rooms/{map}/{room}`.
    pub fn room(&self, key: Key) -> Option<Value> {
        let room: &Room = &self.rooms[*self.room_ix.get(&key)?];
        let db = room.db.map(|i| self.db_rooms.row(i));
        let desc: Vec<String> = db
            .map(|d| {
                (0..7)
                    .map(|i| d.s(&format!("desc{i}")).trim_end().to_string())
                    .filter(|l| !l.trim().is_empty())
                    .collect()
            })
            .unwrap_or_default();
        let exits: Vec<Value> = room
            .exits
            .iter()
            .map(|e| {
                let slot = super::mudset::DIRECTIONS
                    .iter()
                    .position(|&(_, name)| name == e.dir);
                json!({
                    "dir": e.dir,
                    "to": e.target.map(|t| self.room_link(t)),
                    "kind": e.kind,
                    "refs": e.refs.iter().map(|&r| self.ref_link(r)).collect::<Vec<_>>(),
                    "rules": e.target.and(slot).and_then(|s| self.exit_rules(room, s)),
                })
            })
            .collect();
        let lair = room.lair.as_ref().map(|l| {
            json!({
                "max": l.max,
                "monsters": l.monsters.iter().map(|&m| self.monster_link(m)).collect::<Vec<_>>(),
                "code": l.code,
                "scripted": l.scripted,
                "group": self.lair_groups.get(&l.group),
            })
        });
        let id = db.map(|d| d.i("id"));
        let state = id
            .and_then(|id| self.room_state_ix.get(&id))
            .map(|&i| self.room_state.row(i));
        let coins = |hid: &str| {
            state.map(|s| {
                summary(
                    Purse {
                        copper: s.i(&format!("{hid}copper")),
                        silver: s.i(&format!("{hid}silver")),
                        gold: s.i(&format!("{hid}gold")),
                        platinum: s.i(&format!("{hid}platinum")),
                        runic: s.i(&format!("{hid}runic")),
                    }
                    .copper_value(),
                )
            })
        };
        let floor: Vec<Value> = id
            .and_then(|id| self.floor_of.get(&id))
            .into_iter()
            .flatten()
            .map(|&i| self.room_floor.row(i))
            .filter(|f| f.i("item") != 0)
            .map(|f| {
                json!({"item": self.item_link(f.i("item")), "hidden": f.i("hidden") != 0,
                            "count": 1 + f.i("count").max(0), "uses": f.i("uses")})
            })
            .collect();
        let here: Vec<Value> = self
            .xref
            .active_in
            .get(&key)
            .into_iter()
            .flatten()
            .map(|&i| self.active_monsters.row(i))
            .map(|a| {
                json!({"monster": self.monster_link(a.i("knownnum")), "name": a.s("name"),
                            "hp": a.i("hp"), "maxhp": a.i("maxhp")})
            })
            .collect();
        let linked: Vec<Value> = self
            .xref
            .linked_from
            .get(&key)
            .into_iter()
            .flatten()
            .map(|&(k, dir)| json!({"room": self.room_link(k), "dir": dir}))
            .collect();
        let extra = db.map(|d| {
            json!({
                "type": named(ROOM_TYPES, d.i("room_type")),
                "gang_house": d.i("ganghouse"),
                "pick_trap": self.spell_link(d.i("picktrap")),
                "death_room": d.i("deathroom"),
                "hangup_room": d.i("huproom"),
                "control_room": d.i("ctlroom"),
                "min_level": d.i("minlevel"),
                "max_level": d.i("maxlevel"),
            })
        });
        Some(json!({
            "map": room.map,
            "room": room.room,
            "name": room.name,
            "description": desc,
            "exits": exits,
            "npc": self.monster_link(room.npc),
            "shop": self.shop_link(room.shop),
            "command": self.text_json(room.cmd),
            "spell": self.spell_link(room.spell),
            "light": room.light,
            "delay": room.delay,
            "placed": room.placed.iter().map(|&n| self.item_link(n)).collect::<Vec<_>>(),
            "lair": lair,
            "spawns": self.spawns(room),
            "db": extra,
            "live": {
                "monsters": here,
                "floor": floor,
                "coins": coins(""),
                "hidden_coins": coins("hid"),
            },
            "linked_from": linked,
            "raw": db.map(|d| d.raw()),
        }))
    }

    // ------------------------------------------------------------ classes and races

    /// The items of `rows` (`item_classes` or `item_races` rows), as links.
    fn items_of(&self, table: &super::raw::Table, rows: Option<&Vec<usize>>) -> Vec<Value> {
        rows.into_iter()
            .flatten()
            .map(|&i| self.item_link(table.row(i).i("item")))
            .collect()
    }

    /// `GET /api/classes`.
    pub fn class_list(&self, q: &HashMap<String, String>) -> Value {
        self.classes
            .iter()
            .filter(|r| matches(r.s("name"), q.get("q").map(String::as_str)))
            .map(|r| {
                json!({
                    "id": r.i("number"),
                    "name": r.s("name"),
                    "magic": magic(r),
                    "weapons": named(WEAPON_CLASSES, r.i("weapon")),
                    "armour": named(ARMOUR_TYPES, r.i("armour")),
                    "combat": r.i("combat"),
                    "exp": r.i("exp"),
                })
            })
            .collect()
    }

    /// `GET /api/classes/{n}`.
    pub fn class(&self, n: i64) -> Option<Value> {
        let r = self.classes.row(*self.class_ix.get(&n)?);
        let (magery, magelvl) = (r.i("magery"), r.i("magelvl"));
        // A caster casts the spells of its school up to its magery level. Spells of level 0
        // are cast only by monsters and items, never learned.
        let mut spells: Vec<R<'_>> = if magery == 0 {
            Vec::new()
        } else {
            self.spells
                .iter()
                .filter(|s| {
                    s.i("magery") == magery && s.i("magelvl") <= magelvl && s.i("level") > 0
                })
                .collect()
        };
        spells.sort_by(|a, b| (a.i("level"), a.s("name")).cmp(&(b.i("level"), b.s("name"))));
        let spells: Vec<Value> = spells
            .iter()
            .map(|s| {
                json!({"spell": self.spell_link(s.i("number")), "level": s.i("level"),
                       "magelvl": s.i("magelvl"), "mana": s.i("mana"), "short": s.s("shortnm")})
            })
            .collect();
        let trainers: Vec<Value> = self
            .shops
            .iter()
            .filter(|s| s.i("shop_type") == SHOP_TRAINING && s.i("trainclass") == n)
            .map(|s| {
                let shop = s.i("number");
                json!({"shop": self.shop_link(shop), "min": s.i("minlevel"), "max": s.i("maxlevel"),
                       "rooms": self.rooms_json(self.xref.shop_rooms.get(&shop))})
            })
            .collect();
        Some(json!({
            "id": n,
            "name": r.s("name"),
            "exp": r.i("exp"),
            "hp_base": r.i("basehp"),
            "hp_random": r.i("hplevel"),
            "magic": magic(r),
            "magery": named(MAGERY_TYPES, magery),
            "magelvl": magelvl,
            "weapons": named(WEAPON_CLASSES, r.i("weapon")),
            "armour": named(ARMOUR_TYPES, r.i("armour")),
            "combat": r.i("combat"),
            "abilities": self.abilities(&self.class_abilities, self.class_abilities_of.get(&n)),
            "titles": self.text(r.i("titles")).map(titles),
            "help": self.help_for(r.s("name")).map(super::ansi::render),
            "spells": spells,
            "trainers": trainers,
            "items": self.items_of(&self.item_classes, self.items_of_class.get(&n)),
            "characters": self.characters.iter().filter(|c| c.i("class") == n).count(),
            // for the experience table's choice of race
            "races": self.race_list(&HashMap::new()),
            "raw": r.raw(),
        }))
    }

    /// `GET /api/classes/{n}/exp?race={race}`: the experience each level needs for this class
    /// and race, their percentages added.
    pub fn class_exp(&self, n: i64, race: i64) -> Option<Value> {
        let class_exp = self.classes.row(*self.class_ix.get(&n)?).i("exp");
        let race_exp = self.races.row(*self.race_ix.get(&race)?).i("exp");
        let modifier = class_exp + race_exp;
        Some(json!({
            "class": self.class_link(n),
            "race": self.race_link(race),
            "class_exp": class_exp,
            "race_exp": race_exp,
            "modifier": modifier,
            "levels": exp_table(modifier, TABLE_LEVELS),
        }))
    }

    /// `GET /api/races`.
    pub fn race_list(&self, q: &HashMap<String, String>) -> Value {
        self.races
            .iter()
            .filter(|r| matches(r.s("name"), q.get("q").map(String::as_str)))
            .map(|r| {
                json!({
                    "id": r.i("number"),
                    "name": r.s("name"),
                    "exp": r.i("exp"),
                    "hp": r.i("hpbonus"),
                    "cp": r.i("basecp"),
                })
            })
            .collect()
    }

    /// `GET /api/races/{n}`.
    pub fn race(&self, n: i64) -> Option<Value> {
        let r = self.races.row(*self.race_ix.get(&n)?);
        let stats: Vec<Value> = [
            ("Strength", "str"),
            ("Intellect", "int"),
            ("Willpower", "wil"),
            ("Agility", "agi"),
            ("Health", "hea"),
            ("Charm", "cha"),
        ]
        .iter()
        .map(|(name, c)| {
            json!({"stat": name, "min": r.i(&format!("min{c}")), "max": r.i(&format!("max{c}"))})
        })
        .collect();
        Some(json!({
            "id": n,
            "name": r.s("name"),
            "exp": r.i("exp"),
            "hp": r.i("hpbonus"),
            "cp": r.i("basecp"),
            "stats": stats,
            "help": self.help_for(r.s("name")).map(super::ansi::render),
            "abilities": self.abilities(&self.race_abilities, self.race_abilities_of.get(&n)),
            "items": self.items_of(&self.item_races, self.items_of_race.get(&n)),
            "characters": self.characters.iter().filter(|c| c.i("race") == n).count(),
            "raw": r.raw(),
        }))
    }

    // ---------------------------------------------------------------------- spells

    /// `GET /api/spells`: the spells players learn (level 1 and up). Level-0 spells, cast
    /// only by monsters, items and rooms, are left out of the list (`all=1` keeps them);
    /// every spell has its page all the same.
    pub fn spell_list(&self, q: &HashMap<String, String>) -> Value {
        let num = |k: &str| q.get(k).and_then(|t| t.trim().parse::<i64>().ok());
        let (school, lvmin, lvmax) = (num("school"), num("lvmin"), num("lvmax"));
        // `school=orphan`: the spells no class learns and nothing uses, at any level
        let orphans = q.get("school").is_some_and(|v| v == "orphan");
        let all = orphans || q.get("all").is_some_and(|v| v == "1");
        self.spells
            .iter()
            .filter(|r| all || r.i("level") > 0)
            .filter(|r| !orphans || !self.xref.spells_used.contains(&r.i("number")))
            .filter(|r| school.is_none_or(|m| r.i("magery") == m))
            .filter(|r| lvmin.is_none_or(|m| r.i("level") >= m))
            .filter(|r| lvmax.is_none_or(|m| r.i("level") <= m))
            .filter(|r| {
                let q = q.get("q").map(String::as_str);
                matches(r.s("name"), q) || matches(r.s("shortnm"), q)
            })
            .map(|r| {
                json!({
                    "id": r.i("number"),
                    "name": r.s("name"),
                    "cmd": r.s("shortnm"),
                    "school": named(MAGERY_TYPES, r.i("magery")),
                    "magelvl": r.i("magelvl"),
                    "level": r.i("level"),
                    "mana": r.i("mana"),
                    "type": named(SPELL_TYPES, r.i("spell_type")),
                    "target": named(SPELL_TARGETS, r.i("target")),
                })
            })
            .collect()
    }

    /// `GET /api/spells/{n}`.
    pub fn spell(&self, n: i64) -> Option<Value> {
        let r = self.spells.row(*self.spell_ix.get(&n)?);
        let (magery, magelvl, level) = (r.i("magery"), r.i("magelvl"), r.i("level"));
        let attack = matches!(r.i("spell_type"), 0..=2);
        // The strength at some caster levels, as silvermere-rules' amount_range has it:
        // `inc` more for every `lvls` levels (none when `lvls` is 0), the level held to the
        // cap, a minimum above the maximum brought down to it.
        let cap = r.i("levelcap");
        let at = |lvl: i64| {
            let l = if cap > 0 { lvl.min(cap) } else { lvl };
            let grow = |inc: &str, lvls: &str| match r.i(lvls) {
                0 => 0,
                d => r.i(inc) * l / d,
            };
            let max = r.i("maxval") + grow("maxinc", "maxlvls");
            let min = (r.i("minval") + grow("mininc", "minlvls")).min(max);
            // the base duration and its growth by level, before the re-roll and bonuses
            let dur = r.i("duration")
                + match r.i("durlvls") {
                    0 => 0,
                    d => l / d * r.i("durinc"),
                };
            json!({"level": lvl, "min": min, "max": max, "duration": dur})
        };
        let grows = ["maxlvls", "minlvls", "durlvls"].iter().any(|c| r.i(c) > 0);
        let mut levels: Vec<i64> = [1, 5, 10, 15, 20, 30, 40, 50, 75, 100]
            .into_iter()
            .filter(|&l| l >= level.max(1))
            .collect();
        if cap > 0 {
            levels.retain(|&l| l <= cap);
            levels.push(cap);
            levels.dedup();
        }
        let strength: Vec<Value> = if grows {
            levels.into_iter().map(at).collect()
        } else {
            vec![at(level.max(1))]
        };
        let classes: Vec<Value> = if magery == 0 || level == 0 {
            Vec::new()
        } else {
            self.classes
                .iter()
                .filter(|c| c.i("magery") == magery && c.i("magelvl") >= magelvl)
                .map(|c| self.class_link(c.i("number")))
                .collect()
        };
        let description = [r.s("desc0"), r.s("desc1")]
            .iter()
            .map(|l| l.trim())
            .filter(|l| !l.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        Some(json!({
            "id": n,
            "name": r.s("name"),
            "cmd": r.s("shortnm"),
            "description": description,
            "school": named(MAGERY_TYPES, magery),
            "magelvl": magelvl,
            "level": level,
            "learned": level > 0 && magery != 0,
            "mana": r.i("mana"),
            "energy": r.i("energy"),
            "difficulty": r.i("diff"),
            "type": named(SPELL_TYPES, r.i("spell_type")),
            "target": named(SPELL_TARGETS, r.i("target")),
            "element": attack.then(|| named(RESIST_TYPES, r.i("element"))),
            "resist": match r.i("resmode") {
                0 => Value::Null,
                m => json!({"when": if m == 1 { "only against Anti-Magic" } else { "always" },
                            "stat": named(STAT_NAMES, r.i("resstat"))}),
            },
            "levelcap": cap,
            "duration": {"base": r.i("duration"), "inc": r.i("durinc"), "lvls": r.i("durlvls"),
                         "reroll": r.i("durlvl")},
            "value": {"min": r.i("minval"), "max": r.i("maxval"),
                      "mininc": r.i("mininc"), "minlvls": r.i("minlvls"),
                      "maxinc": r.i("maxinc"), "maxlvls": r.i("maxlvls")},
            "strength": strength,
            "abilities": self.abilities(&self.spell_abilities, self.spell_abilities_of.get(&n)),
            "messages": self.message_json(r.i("msgnum")),
            "orphan": !self.xref.spells_used.contains(&n),
            "classes": classes,
            "used": self.spell_users(n),
            "raw": r.raw(),
        }))
    }

    /// Everything that casts, links, negates or traps with spell `n`.
    fn spell_users(&self, n: i64) -> Value {
        let mut monsters: Vec<Value> = Vec::new();
        for m in self.monsters.iter() {
            let id = m.i("number");
            let mut how: Vec<String> = Vec::new();
            for &i in self.monster_spells_of.get(&id).into_iter().flatten() {
                let c = self.monster_spells.row(i);
                if c.i("spell") == n {
                    how.push(format!("casts ({}%, level {})", c.i("pct"), c.i("level")));
                }
            }
            for c in self.web_casts.iter() {
                if c.i("monster") == id && c.i("spell") == n {
                    how.push(format!("by a pack's script: {}", c.s("cast_when")));
                }
            }
            for &i in self.monster_attacks_of.get(&id).into_iter().flatten() {
                let a = self.monster_attacks.row(i);
                match a.i("kind") {
                    2 if a.i("accuracy") == n => how.push(format!(
                        "spell attack ({}% of attacks, level {})",
                        a.i("pct"),
                        a.i("max")
                    )),
                    1 if a.i("hitspell") == n => how.push("on a hit".into()),
                    _ => {}
                }
            }
            if m.i("deathspell") == n {
                how.push("when it dies".into());
            }
            if m.i("createspell") == n {
                how.push("when it appears".into());
            }
            if !how.is_empty() {
                monsters.push(json!({"monster": self.monster_link(id), "how": how.join(", ")}));
            }
        }
        let by_ability = |table: &super::raw::Table, owner: &str, link: &dyn Fn(i64) -> Value| {
            table
                .iter()
                .filter(|a| a.i("value") == n)
                .filter_map(|a| {
                    let name = named(ABILITY_NAMES, a.i("ability"));
                    SPELL_ABILITIES
                        .contains(&name.as_str())
                        .then(|| json!({"link": link(a.i(owner)), "how": name}))
                })
                .collect::<Vec<_>>()
        };
        let mut items = by_ability(&self.item_abilities, "item", &|i| self.item_link(i));
        items.extend(
            self.item_negates
                .iter()
                .filter(|x| x.i("spell") == n)
                .map(|x| json!({"link": self.item_link(x.i("item")), "how": "Negates"})),
        );
        let spells = by_ability(&self.spell_abilities, "spell", &|s| self.spell_link(s));
        let mut rooms: Vec<Value> = Vec::new();
        for room in &self.rooms {
            let key = (room.map, room.room);
            if room.spell == n {
                rooms.push(json!({"room": self.room_link(key), "how": "room spell"}));
            }
            if room
                .db
                .is_some_and(|d| self.db_rooms.row(d).i("picktrap") == n)
            {
                rooms.push(json!({"room": self.room_link(key), "how": "pick-lock trap"}));
            }
        }
        let mut spells = spells;
        for (owner, how) in self
            .xref
            .scripts
            .get(&(Thing::Spell, n))
            .into_iter()
            .flatten()
        {
            match *owner {
                Owner::Room(key) => rooms.push(json!({"room": self.room_link(key), "how": how})),
                Owner::Item(i) => items.push(json!({"link": self.item_link(i), "how": how})),
                Owner::Monster(m) => {
                    monsters.push(json!({"monster": self.monster_link(m), "how": how}))
                }
                Owner::Spell(s) => spells.push(json!({"link": self.spell_link(s), "how": how})),
            }
        }
        for &(key, dir) in self.xref.spell_exits.get(&n).into_iter().flatten() {
            rooms.push(json!({"room": self.room_link(key), "how": format!("exit {dir}")}));
        }
        json!({"monsters": monsters, "items": items, "spells": spells, "rooms": rooms})
    }

    // ---------------------------------------------------------------------- search

    /// `GET /api/search?q=`: matches across items, monsters and rooms; `m/r` is a room.
    pub fn search(&self, q: &str) -> Value {
        const MAX: usize = 12;
        let q = q.trim();
        let mut out = Vec::new();
        if let Some((m, r)) = q.split_once('/')
            && let (Ok(m), Ok(r)) = (m.trim().parse::<i64>(), r.trim().parse::<i64>())
            && self.room_ix.contains_key(&(m, r))
        {
            out.push(json!({"kind": "room", "hint": format!("room {m}/{r}"), "link": self.room_link((m, r))}));
        }
        if q.is_empty() {
            return json!(out);
        }
        let num = q.parse::<i64>().ok();
        let hit = |name: &str, n: i64| num == Some(n) || matches(name, Some(q));
        for r in self
            .items
            .iter()
            .filter(|r| hit(r.s("name"), r.i("number")))
            .take(MAX)
        {
            out.push(
                json!({"kind": "item", "hint": named(CATEGORIES, r.i("item_type")),
                            "link": self.item_link(r.i("number"))}),
            );
        }
        for r in self
            .monsters
            .iter()
            .filter(|r| hit(r.s("name"), r.i("number")))
            .take(MAX)
        {
            out.push(
                json!({"kind": "monster", "hint": format!("{} XP", kill_xp(r)),
                            "link": self.monster_link(r.i("number"))}),
            );
        }
        for (table, kind, link) in [
            (
                &self.classes,
                "class",
                Self::class_link as fn(&Self, i64) -> Value,
            ),
            (&self.races, "race", Self::race_link),
            (&self.spells, "spell", Self::spell_link),
            (&self.shops, "shop", Self::shop_link),
        ] {
            for r in table.iter().filter(|r| matches(r.s("name"), Some(q))) {
                out.push(json!({"kind": kind, "hint": kind, "link": link(self, r.i("number"))}));
            }
        }
        for c in self
            .characters
            .iter()
            .filter(|c| {
                matches(
                    &crate::characters::full_name(c.s("firstname"), c.s("lastname")),
                    Some(q),
                )
            })
            .take(MAX)
        {
            out.push(
                json!({"kind": "character", "hint": format!("level {}", c.i("level")),
                            "link": self.character_link(c.i("id"))}),
            );
        }
        out.extend(self.help_hits(q, MAX));
        if num.is_none() {
            for r in self
                .rooms
                .iter()
                .filter(|r| matches(&r.name, Some(q)))
                .take(MAX)
            {
                out.push(
                    json!({"kind": "room", "hint": format!("room {}/{}", r.map, r.room),
                                "link": self.room_link((r.map, r.room))}),
                );
            }
        }
        json!(out)
    }

    /// `GET /api/meta`.
    /// The build the snapshot was read from: when, from which scripts folder, the packs run
    /// and why they didn't, if they didn't.
    fn build_meta(&self) -> Value {
        let Some(b) = self.build.iter().next() else {
            return Value::Null;
        };
        let scripts = b.s("scripts");
        let error = b.s("pack_error");
        json!({
            "built_at": b.i("built_at"),
            "scripts": (!scripts.is_empty()).then_some(scripts),
            "scripts_run": b.i("scripts_run"),
            "new_names": b.i("new_names") != 0,
            "pack_error": (!error.is_empty()).then_some(error),
            "packs": self.web_packs.iter().map(|p| p.s("name")).collect::<Vec<_>>(),
        })
    }

    pub fn meta(&self) -> Value {
        json!({
            "loaded_at": self.loaded_at,
            "source": self.source,
            "build": self.build_meta(),
            "rooms_from": match &self.set {
                Some((path, info)) => json!({"kind": "set", "path": path, "info": info}),
                None => json!({"kind": "database", "set_error": self.set_error}),
            },
            "counts": {
                "items": self.items.len(),
                "monsters": self.monsters.len(),
                "rooms": self.rooms.len(),
                "maps": self.maps.len(),
                "classes": self.classes.len(),
                "help": self.help_topics.iter().filter(|t| t.s("words") != "Help ?").count(),
                "races": self.races.len(),
                "gangs": self.gangs.len(),
                "orphan_monsters": self.monsters.len() - self.xref.monsters_used.len(),
                "spells": self.spells.iter().filter(|s| s.i("level") > 0).count(),
                "orphan_spells": self.spells.len() - self.xref.spells_used.len(),
                "shops": self.shops.iter().filter(|s| s.i("shop_type") != SHOP_GANG).count(),
                "characters": self.characters.len(),
            },
            "enums": {
                "item_types": CATEGORIES,
                "shop_types": silvermere_types::names::SHOP_TYPES,
                "worn": WORN_LOCATIONS,
                "weapon_types": WEAPON_TYPES,
                "schools": MAGERY_TYPES,
                "monster_types": MONSTER_TYPES,
                "alignments": ALIGNMENTS,
            },
        })
    }
}

fn currency(r: R<'_>) -> Currency {
    Currency::from_code(u16::try_from(r.i("currency").max(0)).unwrap_or(5))
}

fn cost_u16(r: R<'_>) -> u16 {
    u16::try_from(r.i("cost").max(0)).unwrap_or(u16::MAX)
}

/// The experience a kill is worth: `exp` times `level`, as combat works it out.
pub fn kill_xp(r: R<'_>) -> i64 {
    r.i("exp").max(0) * r.i("level")
}

/// A class's magic in words: "Mage 3", or "None".
fn magic(r: R<'_>) -> String {
    match r.i("magery") {
        0 => "None".into(),
        m => format!("{} {}", named(MAGERY_TYPES, m), r.i("magelvl")),
    }
}

/// A class's title block as level ranges: line N is level N, `male|female`; blank lines
/// don't count (as `class_title` reads it in the engine). Runs of the same title are joined.
pub fn titles(block: &str) -> Value {
    let mut out: Vec<(usize, usize, String, Option<String>)> = Vec::new();
    for (i, line) in block
        .split(['\r', '\n'])
        .filter(|l| !l.is_empty())
        .enumerate()
    {
        let level = i + 1;
        let mut parts = line.splitn(2, '|');
        let male = parts.next().unwrap_or("").trim_end().to_string();
        let female = parts
            .next()
            .map(|f| f.split('|').next().unwrap_or("").trim_end().to_string())
            .filter(|f| !f.is_empty());
        match out.last_mut() {
            Some(last) if last.2 == male && last.3 == female => last.1 = level,
            _ => out.push((level, level, male, female)),
        }
    }
    out.into_iter()
        .map(|(from, to, male, female)| json!({"from": from, "to": to, "male": male, "female": female}))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_by_level_with_runs_joined() {
        let t = titles("Apprentice\r\nNovice\r\n\r\nNovice\r\nLord|Lady\r\n");
        assert_eq!(
            t,
            json!([
                {"from": 1, "to": 1, "male": "Apprentice", "female": null},
                {"from": 2, "to": 3, "male": "Novice", "female": null},
                {"from": 4, "to": 4, "male": "Lord", "female": "Lady"},
            ])
        );
    }
}
