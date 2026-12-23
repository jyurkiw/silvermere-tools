//! What it takes to get through a room's exits, and which monsters the room makes: the
//! map's hover card and the room page.
//!
//! The exits' parameters come from the database's `room_exits`, read through silvermere's
//! own [`Exit::params`]. The chances are the server's rules (silvermere-engine's `movement`
//! and `commands` modules), written out with each exit's numbers:
//!
//! - PICKLOCK: a Door's or Gate's lock opens on d100 under Picklocks plus its bonus
//!   (`par2`), a Key exit's under Picklocks plus its pick bonus (`par3`).
//! - BASH: a Door or Gate breaks on d100 under Strength plus its bonus. A Key exit can't
//!   be bashed.
//! - SEARCH: a Hidden exit that needs searching is found on d100 under Perception − 15,
//!   at least 3 (a script may add to it). A Trap is found on d100 under Traps; a Spell
//!   Trap is never found by searching.
//! - DISARM: only an armed trap: d100 under Disarm. A Trap missed by 10 or more goes off,
//!   and so does any missed Spell Trap.

use serde_json::{Value, json};
use silvermere_types::enums::ExitType;
use silvermere_types::flags::ExitFlags;
use silvermere_types::ids::RoomId;
use silvermere_types::records::{Exit, ExitParams, Lock, TrapState};

use super::raw::R;
use super::world::{Room, World};

const ROOM_SHOP: i64 = 1;
const ROOM_ARENA: i64 = 2;
const ROOM_LAIR: i64 = 3;
const ROOM_NORMAL: i64 = 0;

/// "Picklocks + 20", "Picklocks − 20", "Picklocks".
fn plus(skill: &str, n: i64) -> String {
    match n {
        0 => skill.to_string(),
        n if n > 0 => format!("{skill} + {n}"),
        n => format!("{skill} − {}", -n),
    }
}

fn lock_word(l: Lock) -> String {
    match l {
        Lock::Open => "open".into(),
        Lock::Closed => "closed".into(),
        Lock::Locked => "locked".into(),
        Lock::Other(n) => format!("state {n}"),
    }
}

fn trap_word(s: TrapState) -> &'static str {
    match s {
        TrapState::Armed => "armed",
        TrapState::Disarmed | TrapState::DisarmedThrows => "disarmed",
        TrapState::Hidden => {
            "not among the exits: springs only on someone who walks into it on purpose"
        }
        TrapState::ArmedThrows => "armed; a failed disarm throws you through",
        TrapState::Other(_) => "in an unknown state",
    }
}

const DISARM_TRAP: &str = "Disarm while armed: d100 under Disarm; a miss by 10 or more sets it off";
const DISARM_SPELL_TRAP: &str = "Disarm while armed: d100 under Disarm; a miss sets it off";

impl World {
    /// The exit of the database's room `id` in direction slot `slot`.
    fn db_exit(&self, id: i64, slot: usize) -> Option<R<'_>> {
        self.exits_of
            .get(&id)?
            .iter()
            .map(|&i| self.room_exits.row(i))
            .find(|e| usize::try_from(e.i("slot")).ok() == Some(slot))
    }

    /// What it takes to get through the exit in direction slot `slot` of `room`: its kind
    /// (`lock`, `hidden`, `trap`), its state now, the chances by the server's rules and what
    /// it names. `None` for an exit with no such rules.
    pub fn exit_rules(&self, room: &Room, slot: usize) -> Option<Value> {
        let id = self.db_rooms.row(room.db?).i("id");
        let row = self.db_exit(id, slot)?;
        let exit = Exit {
            target: RoomId(0),
            kind: ExitType::from_code(u16::try_from(row.i("exit_type")).ok()?),
            par1: row.i("par1") as u32,
            par2: row.i("par2") as i16,
            par3: row.i("par3") as i32,
            par4: row.i("par4") as i32,
        };
        let (group, ty, state, rules, links): (&str, &str, String, Vec<String>, Vec<Value>) =
            match exit.params() {
                ExitParams::Door(d) | ExitParams::Gate(d) => {
                    let ty = if exit.kind == ExitType::Gate {
                        "Gate"
                    } else {
                        "Door"
                    };
                    let b = i64::from(d.bonus);
                    let mut rules = vec![
                        format!("Pick the lock: d100 under {}", plus("Picklocks", b)),
                        format!("Bash: d100 under {}", plus("Strength", b)),
                    ];
                    if b > 0 {
                        rules.push("Can't be locked".into());
                    }
                    let key = self.item_link(i64::from(d.key.0));
                    let links = if key.is_null() {
                        vec![]
                    } else {
                        vec![json!({"label": "Key", "link": key})]
                    };
                    ("lock", ty, lock_word(d.lock), rules, links)
                }
                ExitParams::Key(k) => (
                    "lock",
                    "Key",
                    lock_word(k.lock),
                    vec![
                        format!(
                            "Pick the lock: d100 under {}",
                            plus("Picklocks", i64::from(k.pick_bonus))
                        ),
                        "Can't be bashed".into(),
                    ],
                    vec![json!({"label": "Key", "link": self.item_link(i64::from(k.key.0))})],
                ),
                ExitParams::Hidden(h) => {
                    let mut rules = Vec::new();
                    if h.flags.contains(ExitFlags::NEEDSEARCH) {
                        rules.push("Search: d100 under Perception − 15 (at least 3)".into());
                    }
                    if h.flags.contains(ExitFlags::PASSABLE) {
                        rules.push("Passable: walk straight through".into());
                    }
                    if h.blocks != 0 {
                        let n = h.blocks.unsigned_abs();
                        rules.push(format!(
                            "Blocked: {n} {} to open{}",
                            if n == 1 { "action" } else { "actions" },
                            if h.blocks < 0 && n > 1 {
                                ", in any order"
                            } else {
                                ""
                            }
                        ));
                    }
                    let state = if h.passable() {
                        "open now"
                    } else {
                        "hidden now"
                    };
                    ("hidden", "Hidden", state.into(), rules, vec![])
                }
                ExitParams::Trap(t) => {
                    let d = i64::from(t.damage);
                    (
                        "trap",
                        "Trap",
                        trap_word(t.state).into(),
                        vec![
                            format!("Springs for {}–{d} damage", d / 2),
                            "Search: d100 under Traps".into(),
                            DISARM_TRAP.into(),
                        ],
                        vec![],
                    )
                }
                ExitParams::SpellTrap(t) => (
                    "trap",
                    "Spell Trap",
                    trap_word(t.state).into(),
                    vec![
                        "Can't be found by searching".into(),
                        DISARM_SPELL_TRAP.into(),
                    ],
                    vec![json!({"label": "Casts", "link": self.spell_link(i64::from(t.spell))})],
                ),
                _ => return None,
            };
        Some(json!({
            "group": group,
            "type": ty,
            "state": state,
            "rules": rules,
            "links": links,
        }))
    }

    /// The monsters `room` makes and when: a Lair up to its most at once; a Normal room now
    /// and then while players are in it or next door; an Arena often while players are in
    /// it; a Shop when the server starts. `None` when it makes none.
    pub fn spawns(&self, room: &Room) -> Option<Value> {
        let d = room.db.map(|i| self.db_rooms.row(i));
        let ty = d.map_or(ROOM_NORMAL, |d| d.i("room_type"));
        let pool = || {
            d.map(|d| {
                self.lair_monsters(
                    d.i("genmonster"),
                    d.i("mongroup"),
                    d.i("minlevel"),
                    d.i("maxlevel"),
                )
            })
            .unwrap_or_default()
        };
        let (how, max, monsters) = match (&room.lair, ty) {
            (Some(l), _) => ("lair", Some(l.max), l.monsters.clone()),
            (None, ROOM_LAIR) => ("lair", d.map(|d| d.i("maxmonsters")), pool()),
            (None, ROOM_NORMAL) => ("random", None, pool()),
            (None, ROOM_ARENA) => ("arena", None, pool()),
            (None, ROOM_SHOP) => ("start", None, pool()),
            _ => return None,
        };
        if monsters.is_empty() {
            return None;
        }
        let note = match how {
            "lair" if room.lair.as_ref().is_some_and(|l| l.scripted) => {
                "A lair a pack's script fills while players are there"
            }
            "lair" => "A lair: refilled up to its most at once while players come by",
            "random" => {
                "Now and then (about 4% every 5 s) while there are more players here than monsters, or next door"
            }
            "arena" => {
                "Often (about 90% every 5 s) while there are more players here than monsters"
            }
            _ => "Made when the server starts",
        };
        Some(json!({
            "how": how,
            "note": note,
            "max": max,
            "monsters": monsters.iter().map(|&m| self.monster_link(m)).collect::<Vec<_>>(),
        }))
    }
}
