//! `smt mudplay-set`: a MudPlay game-data set of the world as the server runs it.
//!
//! MudPlay reads the game from a set: one JSON file per table (`Monsters.json`,
//! `Rooms.json`, ...) in the columns of Nightmare Redux's MDB export, in a folder of its
//! `game data` folder. The server's script packs add records to the world at start
//! (`sm.define.monster`, `sm.define.room`) without writing them to the database, so a set
//! imported from the stock MDB has none of them, and MudPlay can't name a pack's monster
//! or place a pack's room.
//!
//! The set is built over a base set imported from the stock MDB:
//!
//! 1. The world is read from the database, and the packs in the scripts folder are run
//!    over it as the server runs them at start (`ids.lock` gives the same numbers;
//!    nothing is written back to it).
//! 2. Every table of the base set is copied as it is.
//! 3. A monster or room the packs added gets a row of its own. One they changed (a stock
//!    room given a new exit) keeps its base row, with only the columns that change
//!    rewritten: each record is put into columns before and after the packs, and a column
//!    whose value differs takes the new one. The columns NMR works out itself (average
//!    damage, where a monster is summoned, a lair's monster list) stay as NMR wrote them.
//!
//! Monsters and rooms are the tables done so far: what MudPlay needs to fight a pack's
//! monster and walk a pack's map.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};
use silvermere_rules::rng::SeededRng;
use silvermere_script::define::install;
use silvermere_script::{
    Budgets, IdLock, Kind, Limits, StockNames, Vm, WorldRecords, load_sources, read_packs,
    script_files,
};
use silvermere_types::enums::{ExitType, MonsterAttackType, RoomType};
use silvermere_types::records::{
    Class, Exit, ExitParams, Item, KnownMonster, Message, Room, Shop, Spell, TextBlock,
};

use crate::db::Db;
use crate::{Error, Result};

/// The tables an NMR export makes, as MudPlay names their files. Only these are copied:
/// the rest of a set's folder (loops, favourites, message edits) is MudPlay's own.
const TABLES: [&str; 10] = [
    "Info", "Classes", "Items", "Lairs", "Monsters", "Races", "Rooms", "Shops", "Spells", "TBInfo",
];

/// The exit columns, in the records' direction order.
const DIRS: [&str; 10] = ["N", "S", "E", "W", "NE", "NW", "SE", "SW", "U", "D"];

/// What the server gives the scripts at start, unless `[scripts]` says otherwise.
const SCRIPT_MEMORY: usize = 64 << 20;

/// What `smt mudplay-set` was asked.
#[derive(Debug, Clone)]
pub struct Options {
    /// The set to build over: one imported from the stock MDB.
    pub base: PathBuf,
    /// The set folder to write.
    pub out: PathBuf,
    /// The server's scripts folder (its `packs` and `ids.lock`).
    pub scripts: PathBuf,
    /// Also count the stock records whose columns, as this command writes them, differ
    /// from the base set's.
    pub verify: bool,
}

/// The records the packs build on and change.
struct World {
    classes: Vec<Class>,
    items: Vec<Item>,
    shops: Vec<Shop>,
    spells: Vec<Spell>,
    text_blocks: Vec<TextBlock>,
    messages: Vec<Message>,
    rooms: Vec<Room>,
    monsters: Vec<KnownMonster>,
}

/// Builds the set; what was done.
pub async fn build(db: &Db, o: &Options) -> Result<String> {
    if same_folder(&o.base, &o.out) {
        return Err(Error::Invalid(
            "the set to write is the base set: write the new set to a folder of its own".into(),
        ));
    }
    let base_monsters = read_table(&o.base, "Monsters")?;
    let base_rooms = read_table(&o.base, "Rooms")?;

    let r = db.repos();
    let mut w = World {
        classes: r.classes().all().await?,
        items: r.items().all().await?,
        shops: r.shops().all().await?,
        spells: r.spells().all().await?,
        text_blocks: r.text_blocks().all().await?,
        messages: r.messages().all().await?,
        rooms: r.rooms().all().await?,
        monsters: r.monsters().all().await?,
    };
    let stock_monsters: BTreeMap<i64, KnownMonster> = w
        .monsters
        .iter()
        .map(|m| (i64::from(m.number.0), m.clone()))
        .collect();
    let stock_rooms: BTreeMap<(i64, i64), Room> =
        w.rooms.iter().map(|r| (room_key(r), r.clone())).collect();
    let stock_cols = Names::of(&w);

    let (scripts, new_names) = run_packs(&o.scripts, &mut w)?;
    let names = Names::of(&w);

    let mut out = Vec::new();
    out.push(format!(
        "{scripts} pack scripts run from {}",
        o.scripts.display()
    ));
    if new_names {
        out.push(
            "warning: the packs name records ids.lock has no number for. Their numbers here \
             are new and may not be the ones the server gives them: start the server once \
             (it writes them to ids.lock), then build the set again."
                .into(),
        );
    }

    // monsters
    let mut monsters = base_monsters.clone();
    let at: HashMap<i64, usize> = index(&monsters, |row| int(row, "Number"));
    let (mut added, mut changed) = (0, 0);
    for m in &w.monsters {
        let n = i64::from(m.number.0);
        let new = monster_columns(m, &names);
        match (stock_monsters.get(&n), at.get(&n)) {
            (Some(old), _) if old == m => {}
            (Some(old), Some(&i)) => {
                patch(&mut monsters[i], &monster_columns(old, &stock_cols), &new);
                changed += 1;
            }
            (_, Some(&i)) => {
                monsters[i] = fresh(&base_monsters, &[("In Game", Value::from(1))], new);
                added += 1;
            }
            (_, None) => {
                monsters.push(fresh(&base_monsters, &[("In Game", Value::from(1))], new));
                added += 1;
            }
        }
    }
    out.push(format!(
        "monsters: {added} added by packs, {changed} changed"
    ));

    // rooms
    let mut rooms = base_rooms.clone();
    let at: HashMap<(i64, i64), usize> = index(&rooms, |row| {
        int(row, "Map Number").zip(int(row, "Room Number"))
    });
    let room_defaults: Vec<(&str, Value)> = DIRS
        .iter()
        .map(|d| (*d, Value::from("0")))
        .chain([("Lair", Value::from("\0")), ("Placed", Value::from("\0"))])
        .collect();
    let stock_list = stock_monsters_vec(&stock_monsters);
    let (mut added, mut changed) = (0, 0);
    for room in &w.rooms {
        let k = room_key(room);
        match (stock_rooms.get(&k), at.get(&k)) {
            (Some(old), _) if old == room => {}
            (Some(old), Some(&i)) => {
                patch(
                    &mut rooms[i],
                    &room_columns(old, &stock_list, &stock_cols),
                    &room_columns(room, &w.monsters, &names),
                );
                changed += 1;
            }
            (_, Some(&i)) => {
                rooms[i] = fresh(
                    &base_rooms,
                    &room_defaults,
                    room_columns(room, &w.monsters, &names),
                );
                added += 1;
            }
            (_, None) => {
                rooms.push(fresh(
                    &base_rooms,
                    &room_defaults,
                    room_columns(room, &w.monsters, &names),
                ));
                added += 1;
            }
        }
    }
    out.push(format!("rooms: {added} added by packs, {changed} changed"));

    if o.verify {
        out.push(verify(
            "Monsters",
            &base_monsters,
            |row| int(row, "Number"),
            stock_monsters
                .values()
                .map(|m| (i64::from(m.number.0), monster_columns(m, &stock_cols))),
        ));
        out.push(verify(
            "Rooms",
            &base_rooms,
            |row| int(row, "Map Number").zip(int(row, "Room Number")),
            stock_rooms
                .values()
                .map(|r| (room_key(r), room_columns(r, &stock_list, &stock_cols))),
        ));
    }

    write_set(&o.base, &o.out, &monsters, &rooms)?;
    out.push(format!(
        "wrote {}: pick it in MudPlay's Game Data menu",
        o.out.display()
    ));
    Ok(out.join("\n"))
}

fn stock_monsters_vec(m: &BTreeMap<i64, KnownMonster>) -> Vec<KnownMonster> {
    m.values().cloned().collect()
}

/// Runs the packs in `dir` over `w` as the server does at start, and puts their records
/// into it: how many scripts ran, and whether they named a record `ids.lock` has no
/// number for.
fn run_packs(dir: &Path, w: &mut World) -> Result<(usize, bool)> {
    if !dir.is_dir() {
        return Err(Error::Invalid(format!(
            "{} isn't a folder: give the server's scripts folder (the one with `packs` and `ids.lock`)",
            dir.display()
        )));
    }
    let fail = |what: &str, e: String| Error::Invalid(format!("{what}:\n{e}"));
    read_packs(dir).map_err(|p| fail("script packs can't run", p.join("\n")))?;
    let mut sources = silvermere_script::pack::manifest_sources(dir);
    for f in script_files(dir).map_err(|e| fail("reading the scripts", e.to_string()))? {
        let text = std::fs::read_to_string(dir.join(&f))
            .map_err(|e| fail(&format!("reading {f}"), e.to_string()))?;
        sources.push((f, text));
    }
    let lock_path = dir.join("ids.lock");
    let lock = match std::fs::read_to_string(&lock_path) {
        Ok(text) => IdLock::parse(&text)
            .map_err(|e| fail(&lock_path.display().to_string(), e.to_string()))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => IdLock::default(),
        Err(e) => return Err(fail(&lock_path.display().to_string(), e.to_string())),
    };
    let vm = Vm::new(Limits {
        memory: SCRIPT_MEMORY,
        budgets: Budgets::default(),
    })
    .map_err(|e| fail("starting the scripts", e.to_string()))?;
    let collector = install(vm.lua(), lock, stock_names(w))
        .map_err(|e| fail("starting the scripts", e.to_string()))?;
    // the server's fixed seed, so a script's top level runs as it does at start
    let mut rng = SeededRng::new(0);
    load_sources(&vm, &sources, &mut rng)
        .map_err(|e| fail("scripts failed to load", e.to_string()))?;
    let (defs, lock) = collector
        .finish()
        .map_err(|e| fail("scripts failed to load", e.join("\n")))?;
    defs.apply(WorldRecords {
        classes: &mut w.classes,
        items: &mut w.items,
        shops: &mut w.shops,
        spells: &mut w.spells,
        text_blocks: &mut w.text_blocks,
        messages: &mut w.messages,
        rooms: &mut w.rooms,
        monsters: &mut w.monsters,
    })
    .map_err(|e| fail("script definitions don't fit the world", e.join("\n")))?;
    Ok((sources.len(), lock.changed()))
}

/// Every record's number and name, for `sm.stock` and for keeping new numbers clear (as
/// the server's `script_world::stock_names`).
fn stock_names(w: &World) -> StockNames {
    let mut names = StockNames::default();
    for c in &w.classes {
        names.add(Kind::Class, i64::from(c.number.0), &c.name);
    }
    for i in &w.items {
        names.add(Kind::Item, i64::from(i.number.0), &i.name);
    }
    for sh in &w.shops {
        names.add(Kind::Shop, i64::from(sh.number.0), &sh.name);
    }
    for sp in &w.spells {
        names.add(Kind::Spell, i64::from(sp.number.0), &sp.name);
    }
    for t in &w.text_blocks {
        names.add(Kind::Text, i64::from(t.number.0), "");
    }
    for m in &w.messages {
        names.add(Kind::Message, i64::from(m.number.0), "");
    }
    for r in &w.rooms {
        names.add_room(r.key.map.0, r.key.room.0);
    }
    for m in &w.monsters {
        names.add(Kind::Monster, i64::from(m.number.0), &m.name);
    }
    names
}

fn room_key(r: &Room) -> (i64, i64) {
    (i64::from(r.key.map.0), i64::from(r.key.room.0))
}

/// The names the columns are written with: messages' texts and spells' names.
struct Names {
    messages: HashMap<i64, [String; 3]>,
    spells: HashMap<i64, String>,
}

impl Names {
    fn of(w: &World) -> Names {
        Names {
            messages: w
                .messages
                .iter()
                .map(|m| (i64::from(m.number.0), m.msgs.clone()))
                .collect(),
            spells: w
                .spells
                .iter()
                .map(|s| (i64::from(s.number.0), s.name.clone()))
                .collect(),
        }
    }
}

/// A monster's columns, as NMR writes them; not the ones NMR works out itself.
fn monster_columns(m: &KnownMonster, names: &Names) -> Map<String, Value> {
    let mut c = Map::new();
    let mut put = |k: &str, v: Value| {
        c.insert(k.to_string(), v);
    };
    put("Number", m.number.0.into());
    put("Name", m.name.clone().into());
    put("Weapon", m.weapon.0.into());
    put("ArmourClass", m.ac.into());
    put("DamageResist", m.dr.into());
    put("Follow%", m.followpct.into());
    put("MagicRes", m.magicres.into());
    put("BSDefense", m.bsdefense.into());
    put("EXP", m.exp.into());
    put("ExpMulti", m.level.into());
    put("HP", m.maxhp.into());
    put("Energy", m.energy.into());
    put("GreetTXT", m.talktext.0.into());
    put("HPRegen", m.hpregen.into());
    put("CharmLVL", m.charmlvl.into());
    put("Type", m.grouprole.code().into());
    put("Undead", m.undead.into());
    put("Align", m.alignment.code().into());
    put("RegenTime", m.regenhrs.into());
    put("GameLimit", m.maxalive.into());
    put("R", m.cash.runic.into());
    put("P", m.cash.platinum.into());
    put("G", m.cash.gold.into());
    put("S", m.cash.silver.into());
    put("C", m.cash.copper.into());
    put("DeathSpell", m.deathspell.0.into());
    put("CreateSpell", m.createspell.0.into());
    let mut before = 0u8;
    for (i, a) in m.attacks.iter().enumerate() {
        let used = a.kind.code() != 0;
        let name = if a.kind == MonsterAttackType::Spell {
            // a spell attack's accuracy is the spell it casts
            names
                .spells
                .get(&i64::from(a.accuracy))
                .cloned()
                .unwrap_or_else(|| "Unknown".into())
        } else if used {
            attack_name(
                names
                    .messages
                    .get(&i64::from(a.hitmsg.0))
                    .map(|m| m[0].as_str()),
            )
        } else {
            "None".to_string()
        };
        put(&format!("AttName-{i}"), name.into());
        put(&format!("AttType-{i}"), a.kind.code().into());
        put(&format!("AttAcc-{i}"), a.accuracy.into());
        put(&format!("Att%-{i}"), a.pct.into());
        let own = if used {
            a.pct.saturating_sub(before)
        } else {
            0
        };
        put(&format!("AttTrue%-{i}"), own.into());
        put(&format!("AttMin-{i}"), a.min.into());
        put(&format!("AttMax-{i}"), a.max.into());
        put(&format!("AttEnergy-{i}"), a.energy.into());
        put(&format!("AttHitSpell-{i}"), a.hitspell.0.into());
        if used {
            before = a.pct;
        }
    }
    for (i, s) in m.spells.iter().enumerate() {
        put(&format!("MidSpell-{i}"), s.spell.0.into());
        put(&format!("MidSpell%-{i}"), s.pct.into());
        put(&format!("MidSpellLVL-{i}"), s.level.into());
    }
    for (i, it) in m.items.iter().enumerate() {
        put(&format!("DropItem-{i}"), it.item.0.into());
        put(&format!("DropItem%-{i}"), it.pct.into());
    }
    for (i, (abil, val)) in m.abilities.iter().enumerate() {
        put(&format!("Abil-{i}"), abil.code().into());
        put(&format!("AbilVal-{i}"), (*val).into());
    }
    c
}

/// An attack's name as NMR gives it: its hit message to the target, without the monster
/// and the damage (`%s rips you for %d damage!` is "rips you").
fn attack_name(hit: Option<&str>) -> String {
    let Some(text) = hit.map(str::trim).filter(|t| !t.is_empty()) else {
        return "Unknown".into();
    };
    // "The %s bites you for %d damage!": what follows the monster
    let text = text.split_once("%s ").map_or(text, |(_, rest)| rest);
    let text = text.split(" for %d").next().unwrap_or(text);
    text.trim_end_matches(['!', '.']).to_string()
}

/// A room's columns, as NMR writes them.
fn room_columns(r: &Room, monsters: &[KnownMonster], names: &Names) -> Map<String, Value> {
    let mut c = Map::new();
    let mut put = |k: &str, v: Value| {
        c.insert(k.to_string(), v);
    };
    put("Map Number", r.key.map.0.into());
    put("Room Number", r.key.room.0.into());
    put("Name", r.name.clone().into());
    put("Light", r.light.into());
    // a shop number only counts in a shop
    let shop = if r.room_type == RoomType::Shop {
        r.shopnum.0
    } else {
        0
    };
    put("Shop", shop.into());
    put("NPC", r.specmon.0.into());
    put("CMD", r.cmdtext.0.into());
    put("Spell", r.roomspell.into());
    put("Lair", lair(r, monsters).into());
    // 0 is the game's default of 5 minutes, and NMR writes it as such
    put(
        "Delay",
        (if r.regendelay == 0 { 5 } else { r.regendelay }).into(),
    );
    let placed: String = r
        .placed
        .iter()
        .filter(|p| p.0 != 0)
        .map(|p| format!("{},", p.0))
        .collect();
    put("Placed", format!("{placed}\0").into());
    for (d, e) in DIRS.iter().zip(r.exits.iter()) {
        put(d, exit(r, e, names).into());
    }
    c
}

/// A lair's monsters, as NMR writes them: `(Max 2): 53,54,[10-1-5-2]`, its monsters then
/// `[group-least index-most index-most monsters]`; `\0` for a room that isn't a lair.
fn lair(r: &Room, monsters: &[KnownMonster]) -> String {
    if r.room_type != RoomType::Lair || r.maxmonsters == 0 {
        return "\0".into();
    }
    let mut mobs: Vec<String> = Vec::new();
    // the room's own monster first, unless it's one of the group's anyway
    let own_in_group = monsters.iter().any(|m| {
        m.number == r.genmonster
            && i64::from(m.montype.code()) == i64::from(r.mongroup)
            && m.genindex >= r.minlevel
            && m.genindex <= r.maxlevel
    });
    if r.genmonster.0 != 0 && !own_in_group {
        mobs.push(r.genmonster.0.to_string());
    }
    // the group's monsters in the room's index range, by index as NMR lists them
    let mut group: Vec<&KnownMonster> = monsters
        .iter()
        .filter(|m| {
            i64::from(m.montype.code()) == i64::from(r.mongroup)
                && m.genindex >= r.minlevel
                && m.genindex <= r.maxlevel
        })
        .collect();
    group.sort_by_key(|m| (m.genindex, m.number.0));
    mobs.extend(group.iter().map(|m| m.number.0.to_string()));
    let list: String = mobs.iter().map(|n| format!("{n},")).collect();
    format!(
        "(Max {}): {list}[{}-{}-{}-{}]",
        r.maxmonsters, r.mongroup, r.minlevel, r.maxlevel, r.maxmonsters
    )
}

/// An exit as NMR writes it: `0` for none, else `map/room` and what it takes to pass.
fn exit(r: &Room, e: &Exit, names: &Names) -> String {
    if e.target.0 == 0 {
        return "0".into();
    }
    let map = if e.kind == ExitType::MapChange {
        i64::from(e.par1)
    } else {
        i64::from(r.key.map.0)
    };
    let to = format!("{map}/{}", e.target.0);
    let how = match e.kind {
        ExitType::Item => format!("Item: {}", e.par1),
        ExitType::Toll => format!("Toll: {}", e.par1),
        ExitType::Spell => format!("Spell Trap: {}", e.par1),
        ExitType::Door | ExitType::Gate => {
            // par2 is the bonus to pick or bash it; NMR shows the skill that takes
            let skill = 1 - i32::from(e.par2);
            let skill = if skill <= 0 {
                "any".to_string()
            } else {
                skill.to_string()
            };
            match (e.par4, e.par2) {
                (0, 0) => "Door".into(),
                (0, _) => format!("Door [{skill} picklocks/strength]"),
                (key, 0) => format!("Key: {key}"),
                (key, _) => format!("Key: {key} [or {skill} picklocks/strength]"),
            }
        }
        ExitType::Trap => format!("Trap, {} damage", e.par1),
        ExitType::Text => {
            let words = names
                .messages
                .get(&i64::from(e.par1))
                .map(|m| {
                    m.iter()
                        .map(|t| t.trim())
                        .filter(|t| !t.is_empty())
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .unwrap_or_default();
            format!("Text: {words}")
        }
        ExitType::Hidden => match e.params() {
            ExitParams::Hidden(h) if h.blocks != 0 => format!(
                "Hidden/Needs {} Actions, {}",
                h.blocks.unsigned_abs(),
                if h.blocks < 0 {
                    "any order"
                } else {
                    "specific order"
                }
            ),
            ExitParams::Hidden(h) if h.passable() => "Hidden/Passable".into(),
            _ => "Hidden/Searchable".into(),
        },
        ExitType::Level => format!("Level: {} to {}", e.par1, e.par2),
        _ => String::new(),
    };
    if how.is_empty() {
        to
    } else {
        format!("{to} ({how})")
    }
}

/// Rewrites the columns of `row` whose value differs between `old` and `new`.
fn patch(row: &mut Map<String, Value>, old: &Map<String, Value>, new: &Map<String, Value>) {
    for (k, v) in new {
        if old.get(k) != Some(v) && row.contains_key(k) {
            row.insert(k.clone(), v.clone());
        }
    }
}

/// A new row: every column of the table (`table`'s first row) at zero or empty, then
/// `defaults`, then `columns`.
fn fresh(
    table: &[Map<String, Value>],
    defaults: &[(&str, Value)],
    columns: Map<String, Value>,
) -> Map<String, Value> {
    let mut row: Map<String, Value> = table
        .first()
        .map(|first| {
            first
                .iter()
                .map(|(k, v)| {
                    let zero = match v {
                        Value::String(_) => Value::from(""),
                        _ => Value::from(0),
                    };
                    (k.clone(), zero)
                })
                .collect()
        })
        .unwrap_or_default();
    for (k, v) in defaults {
        row.insert((*k).to_string(), v.clone());
    }
    for (k, v) in columns {
        if table.is_empty() || row.contains_key(&k) {
            row.insert(k, v);
        }
    }
    row
}

fn int(row: &Map<String, Value>, key: &str) -> Option<i64> {
    row.get(key).and_then(Value::as_i64)
}

fn index<K: std::hash::Hash + Eq>(
    rows: &[Map<String, Value>],
    key: impl Fn(&Map<String, Value>) -> Option<K>,
) -> HashMap<K, usize> {
    rows.iter()
        .enumerate()
        .filter_map(|(i, row)| key(row).map(|k| (k, i)))
        .collect()
}

/// How many stock records' columns, as this command writes them, differ from `table`'s,
/// by column: where the mapping and NMR's export disagree.
fn verify<K: std::hash::Hash + Eq>(
    name: &str,
    table: &[Map<String, Value>],
    key: impl Fn(&Map<String, Value>) -> Option<K>,
    records: impl Iterator<Item = (K, Map<String, Value>)>,
) -> String {
    let at = index(table, key);
    let (mut records_n, mut missing) = (0, 0);
    let mut differ: BTreeMap<String, usize> = BTreeMap::new();
    let mut example: BTreeMap<String, String> = BTreeMap::new();
    for (k, cols) in records {
        records_n += 1;
        let Some(&i) = at.get(&k) else {
            missing += 1;
            continue;
        };
        for (c, v) in &cols {
            if let Some(b) = table[i].get(c)
                && !same(b, v)
            {
                *differ.entry(c.clone()).or_default() += 1;
                example
                    .entry(c.clone())
                    .or_insert_with(|| format!("{} has {b}, smt writes {v}", row_name(&table[i])));
            }
        }
    }
    let mut out =
        format!("verify {name}: {records_n} stock records, {missing} not in the base set");
    if differ.is_empty() {
        out.push_str("; every column agrees");
    } else {
        let mut cols: Vec<_> = differ.into_iter().collect();
        cols.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        out.push_str("; columns that differ:");
        for (c, n) in cols {
            let e = example.get(&c).map(String::as_str).unwrap_or("");
            out.push_str(&format!("\n  {c}: {n} (e.g. {e})"));
        }
    }
    out
}

/// A row as a person finds it: `monster 50`, `room 1/47`.
fn row_name(row: &Map<String, Value>) -> String {
    match (
        int(row, "Number"),
        int(row, "Map Number"),
        int(row, "Room Number"),
    ) {
        (Some(n), _, _) => format!("monster {n}"),
        (_, Some(m), Some(r)) => format!("room {m}/{r}"),
        _ => "a row".into(),
    }
}

/// Equal, a whole number and the same float counting as one.
fn same(a: &Value, b: &Value) -> bool {
    match (a.as_f64(), b.as_f64()) {
        (Some(x), Some(y)) => x == y,
        _ => a == b,
    }
}

fn read_table(dir: &Path, table: &str) -> Result<Vec<Map<String, Value>>> {
    let path = dir.join(format!("{table}.json"));
    let text = std::fs::read_to_string(&path).map_err(|e| {
        Error::Invalid(format!(
            "{}: {e} (the base must be a MudPlay set imported from the stock MDB)",
            path.display()
        ))
    })?;
    serde_json::from_str(&text).map_err(|e| Error::Invalid(format!("{}: {e}", path.display())))
}

fn write_json(path: &Path, rows: &[Map<String, Value>]) -> Result<()> {
    let text = serde_json::to_string_pretty(rows)
        .map_err(|e| Error::Invalid(format!("{}: {e}", path.display())))?;
    std::fs::write(path, text).map_err(|e| Error::Invalid(format!("{}: {e}", path.display())))
}

/// Writes the set's tables into `out`, leaving anything else there (a set MudPlay has
/// already used keeps its loops and edits).
fn write_set(
    base: &Path,
    out: &Path,
    monsters: &[Map<String, Value>],
    rooms: &[Map<String, Value>],
) -> Result<()> {
    let io = |p: &Path, e: std::io::Error| Error::Invalid(format!("{}: {e}", p.display()));
    std::fs::create_dir_all(out).map_err(|e| io(out, e))?;
    for t in TABLES {
        let from = base.join(format!("{t}.json"));
        let to = out.join(format!("{t}.json"));
        match t {
            "Monsters" => write_json(&to, monsters)?,
            "Rooms" => write_json(&to, rooms)?,
            "Info" if from.exists() => {
                let mut info = read_table(base, "Info")?;
                if let Some(first) = info.first_mut() {
                    first.insert("Custom".into(), "silvermere packs (smt mudplay-set)".into());
                }
                write_json(&to, &info)?;
            }
            _ if from.exists() => {
                std::fs::copy(&from, &to).map_err(|e| io(&from, e))?;
            }
            _ => {}
        }
    }
    Ok(())
}

fn same_folder(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(x), Ok(y)) => x == y,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use silvermere_script::define::blank_monster;
    use silvermere_types::ids::{MapId, MonsterNo, RoomId, RoomKey};

    fn names() -> Names {
        Names {
            messages: HashMap::from([(
                12,
                ["go manhole".into(), "go man".into(), "enter manhole".into()],
            )]),
            spells: HashMap::new(),
        }
    }

    fn room(map: u32, n: u32) -> Room {
        Room::blank(RoomKey {
            map: MapId(map),
            room: RoomId(n),
        })
    }

    fn exit_to(target: u32, kind: ExitType, par1: u32, par2: i16, par4: i32) -> Exit {
        Exit {
            target: RoomId(target),
            kind,
            par1,
            par2,
            par3: 0,
            par4,
        }
    }

    #[test]
    fn attack_names_are_the_hit_message_without_monster_or_damage() {
        assert_eq!(
            attack_name(Some("The %s bites you for %d damage!")),
            "bites you"
        );
        assert_eq!(
            attack_name(Some("%s stabs you for %d damage!")),
            "stabs you"
        );
        assert_eq!(attack_name(Some("")), "Unknown");
        assert_eq!(attack_name(None), "Unknown");
    }

    #[test]
    fn exits_are_written_as_nmr_writes_them() {
        let r = room(1, 47);
        let n = names();
        let e = |x: Exit| exit(&r, &x, &n);
        assert_eq!(e(Exit::NONE), "0");
        assert_eq!(e(exit_to(46, ExitType::Normal, 0, 0, 0)), "1/46");
        // a map change leads into the map its par1 names
        assert_eq!(e(exit_to(1, ExitType::MapChange, 19, 0, 0)), "19/1");
        assert_eq!(
            e(exit_to(55, ExitType::Item, 924, 0, 0)),
            "1/55 (Item: 924)"
        );
        assert_eq!(e(exit_to(1381, ExitType::Gate, 2, 0, 0)), "1/1381 (Door)");
        assert_eq!(
            e(exit_to(111, ExitType::Door, 2, -800, 0)),
            "1/111 (Door [801 picklocks/strength])"
        );
        assert_eq!(
            e(exit_to(600, ExitType::Door, 2, 10, 0)),
            "1/600 (Door [any picklocks/strength])"
        );
        assert_eq!(
            e(exit_to(539, ExitType::Gate, 2, -100, 1416)),
            "1/539 (Key: 1416 [or 101 picklocks/strength])"
        );
        assert_eq!(
            e(exit_to(607, ExitType::Text, 12, 0, 0)),
            "1/607 (Text: go manhole, go man, enter manhole)"
        );
        assert_eq!(
            e(exit_to(264, ExitType::Trap, 45, 0, 0)),
            "1/264 (Trap, 45 damage)"
        );
    }

    #[test]
    fn a_lair_lists_its_own_monster_then_its_group_by_index() {
        let mut r = room(19, 4);
        r.room_type = RoomType::Lair;
        r.maxmonsters = 2;
        r.mongroup = 6;
        r.minlevel = 30;
        r.maxlevel = 31;
        r.genmonster = MonsterNo(9000);
        let mut a = blank_monster(MonsterNo(190));
        a.montype = silvermere_types::enums::MonsterType::from_code(6);
        a.genindex = 31;
        let mut b = a.clone();
        b.number = MonsterNo(781);
        b.genindex = 30;
        let own = blank_monster(MonsterNo(9000));
        assert_eq!(lair(&r, &[a, b, own]), "(Max 2): 9000,781,190,[6-30-31-2]");
        r.room_type = RoomType::Normal;
        assert_eq!(lair(&r, &[]), "\0");
    }

    #[test]
    fn a_changed_row_takes_only_the_columns_that_changed() {
        let row = |pairs: &[(&str, Value)]| -> Map<String, Value> {
            pairs
                .iter()
                .map(|(k, v)| ((*k).to_string(), v.clone()))
                .collect()
        };
        // the base keeps what NMR wrote (the lever action on N) where smt's columns agree
        let mut base = row(&[
            ("N", "Action [on the N exit]: pull lever".into()),
            ("W", "0".into()),
            ("Delay", 5.into()),
        ]);
        let old = row(&[("N", "1/46".into()), ("W", "0".into()), ("Delay", 5.into())]);
        let new = row(&[
            ("N", "1/46".into()),
            ("W", "19/1".into()),
            ("Delay", 5.into()),
        ]);
        patch(&mut base, &old, &new);
        assert_eq!(base["N"], "Action [on the N exit]: pull lever");
        assert_eq!(base["W"], "19/1");
    }

    #[test]
    fn a_new_row_has_every_column_of_the_table() {
        let table = vec![
            [
                ("Number", Value::from(1)),
                ("Name", "rat".into()),
                ("AvgDmg", 6.5.into()),
            ]
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect::<Map<String, Value>>(),
        ];
        let mut cols = Map::new();
        cols.insert("Number".into(), 9000.into());
        cols.insert("Name".into(), "goblin tribesman".into());
        cols.insert("Unknown column".into(), 1.into());
        let r = fresh(&table, &[("In Game", 1.into())], cols);
        assert_eq!(r["Number"], 9000);
        assert_eq!(r["Name"], "goblin tribesman");
        assert_eq!(r["AvgDmg"], 0);
        assert_eq!(r["In Game"], 1);
        assert!(!r.contains_key("Unknown column"));
    }
}
