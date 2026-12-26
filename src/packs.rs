//! The server's script packs, run over the world as the server runs them at start.
//!
//! `smt mudplay-set` and the website database both need the world as the packs leave it:
//! the records are read from the database, the packs in the server's scripts folder are run
//! over them (`ids.lock` gives the same numbers; nothing is written back to it), and their
//! definitions are applied. The definitions also say which pack made or changed each record
//! ([`Definitions::origins`]).

use std::collections::BTreeMap;
use std::path::Path;

use silvermere_rules::rng::SeededRng;
use silvermere_script::define::install;
use silvermere_script::{
    Budgets, Definitions, IdLock, Kind, Limits, Manifest, StockNames, Vm, WorldRecords,
    load_sources, read_packs, script_files,
};
use silvermere_types::records::{
    Class, Item, KnownMonster, Message, Race, Room, Shop, Spell, TextBlock,
};

use crate::{Error, Result};

/// What the server gives the scripts at start, unless `[scripts]` says otherwise.
const SCRIPT_MEMORY: usize = 64 << 20;

/// The records the packs build on and change.
#[derive(Debug, Clone, Default)]
pub struct Records {
    pub classes: Vec<Class>,
    pub races: Vec<Race>,
    pub items: Vec<Item>,
    pub shops: Vec<Shop>,
    pub spells: Vec<Spell>,
    pub text_blocks: Vec<TextBlock>,
    pub messages: Vec<Message>,
    pub rooms: Vec<Room>,
    pub monsters: Vec<KnownMonster>,
}

impl Records {
    /// Every record the packs build on, from `db`.
    pub async fn read(db: &silvermere_db::pool::Db) -> Result<Self> {
        Ok(Records {
            classes: db.classes().all().await?,
            races: db.races().all().await?,
            items: db.items().all().await?,
            shops: db.shops().all().await?,
            spells: db.spells().all().await?,
            text_blocks: db.text_blocks().all().await?,
            messages: db.messages().all().await?,
            rooms: db.rooms().all().await?,
            monsters: db.monsters().all().await?,
        })
    }
}

/// What a run of the packs did.
pub struct Ran {
    /// The scripts run.
    pub scripts: usize,
    /// The packs named records `ids.lock` has no number for: their numbers here may not be
    /// the server's.
    pub new_names: bool,
    /// The packs, in load order.
    pub packs: Vec<Manifest>,
    /// Their definitions, already applied.
    pub defs: Definitions,
}

/// The lairs the packs fill from their hooks (`sm.define.lair`), by map and room: the monsters
/// each can hold and the most at once. A room declared twice holds what both say.
pub fn scripted_lairs(defs: &Definitions) -> BTreeMap<(i64, i64), (Vec<i64>, i64)> {
    let mut out: BTreeMap<(i64, i64), (Vec<i64>, i64)> = BTreeMap::new();
    for l in &defs.lairs {
        let (monsters, max) = out
            .entry((i64::from(l.map), i64::from(l.room)))
            .or_default();
        *max = (*max).max(i64::from(l.max));
        for &m in &l.monsters {
            if !monsters.contains(&m) {
                monsters.push(m);
            }
        }
    }
    out
}

/// Runs the packs in the scripts folder `dir` over `w` as the server does at start, and puts
/// their records into it.
pub fn run(dir: &Path, w: &mut Records) -> Result<Ran> {
    if !dir.is_dir() {
        return Err(Error::Invalid(format!(
            "{} isn't a folder: give the server's scripts folder (the one with `packs` and `ids.lock`)",
            dir.display()
        )));
    }
    let fail = |what: &str, e: String| Error::Invalid(format!("{what}:\n{e}"));
    let packs = read_packs(dir).map_err(|p| fail("script packs can't run", p.join("\n")))?;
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
        races: &mut w.races,
        items: &mut w.items,
        shops: &mut w.shops,
        spells: &mut w.spells,
        text_blocks: &mut w.text_blocks,
        messages: &mut w.messages,
        rooms: &mut w.rooms,
        monsters: &mut w.monsters,
    })
    .map_err(|e| fail("script definitions don't fit the world", e.join("\n")))?;
    Ok(Ran {
        scripts: sources.len(),
        new_names: lock.changed(),
        packs,
        defs,
    })
}

/// Every record's number and name, for `sm.stock` and for keeping new numbers clear (as
/// the server's `script_world::stock_names`).
fn stock_names(w: &Records) -> StockNames {
    let mut names = StockNames::default();
    for c in &w.classes {
        names.add(Kind::Class, i64::from(c.number.0), &c.name);
    }
    for r in &w.races {
        names.add(Kind::Race, i64::from(r.number.0), &r.name);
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
