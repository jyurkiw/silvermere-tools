//! A MudPlay game-data set (the folder `smt mudplay-set` writes): its rooms and lairs.
//!
//! The web page's Rooms tab is built from the set's `Rooms.json`, which holds the world as
//! the server runs it (with the mods' rooms) and already puts each exit into words, as NMR
//! does: `1/1381 (Door [21 picklocks/strength])`, `12/55 (Item: 924)`. This module reads
//! those words back into a target room and links to the items, spells, classes, races and
//! rooms they name; whatever it doesn't know stays as written.

use std::collections::HashMap;
use std::path::Path;

use serde_json::Value;

use crate::{Error, Result};

/// The set's exit columns, in the game's direction order, with the direction's name.
pub const DIRECTIONS: &[(&str, &str)] = &[
    ("N", "north"),
    ("S", "south"),
    ("E", "east"),
    ("W", "west"),
    ("NE", "northeast"),
    ("NW", "northwest"),
    ("SE", "southeast"),
    ("SW", "southwest"),
    ("U", "up"),
    ("D", "down"),
];

/// Something an exit or lair names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ref {
    Item(i64),
    Spell(i64),
    Class(i64),
    Race(i64),
    Room(i64, i64),
}

/// An exit, or an action on an exit (which has no target of its own).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exit {
    /// The direction's name: "north".
    pub dir: &'static str,
    /// Where it leads; `None` for an action.
    pub target: Option<(i64, i64)>,
    /// The exit's kind in words: "Normal", "Door [21 picklocks/strength]", "Item: 924".
    pub kind: String,
    /// What the words name.
    pub refs: Vec<Ref>,
}

/// A room's lair: the most monsters, the monsters it makes and its group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lair {
    pub max: i64,
    pub monsters: Vec<i64>,
    /// The `Lairs.json` key: the first three parts of the code, "29-13-13".
    pub group: String,
    /// The code as written: "29-13-13-2".
    pub code: String,
    /// A pack's script fills it: it has no group or code.
    pub scripted: bool,
}

/// A room of the set.
#[derive(Debug, Clone)]
pub struct Room {
    pub map: i64,
    pub room: i64,
    pub name: String,
    pub light: i64,
    pub shop: i64,
    pub npc: i64,
    pub cmd: i64,
    pub spell: i64,
    pub delay: i64,
    pub placed: Vec<i64>,
    pub lair: Option<Lair>,
    pub exits: Vec<Exit>,
}

/// A set read from its folder.
#[derive(Debug)]
pub struct Set {
    /// The folder.
    pub path: String,
    /// `Info.json`'s record.
    pub info: Value,
    pub rooms: Vec<Room>,
    /// `Lairs.json`'s records by `GroupIndex`.
    pub lairs: HashMap<String, Value>,
}

fn read(dir: &Path, name: &str) -> Result<Value> {
    let p = dir.join(name);
    let text = std::fs::read_to_string(&p)
        .map_err(|e| Error::Config(format!("MudPlay set: {}: {e}", p.display())))?;
    serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|e| Error::Config(format!("MudPlay set: {}: {e}", p.display())))
}

fn int(v: &Value, key: &str) -> i64 {
    match v.get(key) {
        Some(Value::Number(n)) => n.as_i64().unwrap_or(0),
        Some(Value::String(s)) => s.trim().parse().unwrap_or(0),
        _ => 0,
    }
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

impl Set {
    /// Reads the set in `dir`.
    pub fn load(dir: &Path) -> Result<Self> {
        let rooms = match read(dir, "Rooms.json")? {
            Value::Array(a) => a.iter().map(room).collect(),
            _ => return Err(Error::Config("MudPlay set: Rooms.json isn't a list".into())),
        };
        let lairs = match read(dir, "Lairs.json") {
            Ok(Value::Array(a)) => a
                .into_iter()
                .map(|l| (text(&l, "GroupIndex").to_string(), l))
                .collect(),
            _ => HashMap::new(),
        };
        let info = match read(dir, "Info.json") {
            Ok(Value::Array(mut a)) if !a.is_empty() => a.swap_remove(0),
            Ok(v @ Value::Object(_)) => v,
            _ => Value::Null,
        };
        Ok(Set {
            path: dir.display().to_string(),
            info,
            rooms,
            lairs,
        })
    }
}

/// One `Rooms.json` record.
fn room(v: &Value) -> Room {
    let exits = DIRECTIONS
        .iter()
        .filter_map(|(col, dir)| exit(dir, v.get(*col)?))
        .collect();
    Room {
        map: int(v, "Map Number"),
        room: int(v, "Room Number"),
        name: text(v, "Name").to_string(),
        light: int(v, "Light"),
        shop: int(v, "Shop"),
        npc: int(v, "NPC"),
        cmd: int(v, "CMD"),
        spell: int(v, "Spell"),
        delay: int(v, "Delay"),
        placed: numbers(text(v, "Placed")),
        lair: lair(text(v, "Lair")),
        exits,
    }
}

/// The numbers of a comma-separated list such as `939,12,\0`.
fn numbers(s: &str) -> Vec<i64> {
    s.split(',')
        .filter_map(|p| p.trim_matches(['\0', ' ']).parse().ok())
        .filter(|&n| n != 0)
        .collect()
}

/// A lair as the set writes it: `(Max 2): 802,832,[29-13-13-2]`.
pub fn lair(s: &str) -> Option<Lair> {
    let rest = s.trim_matches('\0').trim().strip_prefix("(Max ")?;
    let (max, rest) = rest.split_once("):")?;
    let (list, code) = rest.split_once('[')?;
    let code = code.trim_end_matches(']').trim().to_string();
    let group = code.splitn(4, '-').take(3).collect::<Vec<_>>().join("-");
    Some(Lair {
        max: max.trim().parse().unwrap_or(0),
        monsters: numbers(list),
        group,
        code,
        scripted: false,
    })
}

/// An exit column: "0" for none, `1/3`, `1/1381 (Door)`, or an action's words.
pub fn exit(dir: &'static str, v: &Value) -> Option<Exit> {
    let s = match v {
        Value::String(s) => s.trim_matches('\0').trim().to_string(),
        Value::Number(n) => n.to_string(),
        _ => return None,
    };
    if s.is_empty() || s == "0" {
        return None;
    }
    let (target, kind) = match target_and_kind(&s) {
        Some((t, k)) => (Some(t), k),
        None => (None, s.clone()),
    };
    let refs = refs(&kind);
    Some(Exit {
        dir,
        target,
        kind,
        refs,
    })
}

/// `1/3` → ((1, 3), "Normal"); `1/1381 (Door)` → ((1, 1381), "Door").
fn target_and_kind(s: &str) -> Option<((i64, i64), String)> {
    let (place, kind) = match s.split_once(' ') {
        Some((p, k)) => (p, k.strip_prefix('(')?.strip_suffix(')')?.to_string()),
        None => (s, "Normal".to_string()),
    };
    let (m, r) = place.split_once('/')?;
    Some(((m.parse().ok()?, r.parse().ok()?), kind))
}

/// The digits right after `pat` in `s`.
fn after(s: &str, pat: &str) -> Option<i64> {
    let rest = &s[s.find(pat)? + pat.len()..];
    let end = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    rest[..end].parse().ok()
}

/// What an exit's words name.
fn refs(kind: &str) -> Vec<Ref> {
    let mut out = Vec::new();
    let mut push = |r: Ref| {
        let zero = matches!(
            r,
            Ref::Item(0) | Ref::Spell(0) | Ref::Class(0) | Ref::Race(0)
        );
        if !zero && !out.contains(&r) {
            out.push(r);
        }
    };
    for pat in ["Item: ", "Key: "] {
        if let Some(n) = after(kind, pat) {
            push(Ref::Item(n));
        }
    }
    if kind.starts_with("Cast: ") {
        for pat in ["pre-", "post-"] {
            if let Some(n) = after(kind, pat) {
                push(Ref::Spell(n));
            }
        }
    }
    if let Some(n) = after(kind, "Spell Trap: ") {
        push(Ref::Spell(n));
    }
    for (pat, f) in [
        ("Class: ", Ref::Class as fn(i64) -> Ref),
        ("Race: ", Ref::Race as fn(i64) -> Ref),
    ] {
        if let Some(rest) = kind.strip_prefix(pat) {
            for part in rest.split(", ") {
                if let Some(n) = part.split(' ').next().and_then(|n| n.parse().ok()) {
                    push(f(n));
                }
            }
        }
    }
    if let Some(i) = kind.find(" exit of room ") {
        let rest = &kind[i + " exit of room ".len()..];
        let place = rest.split(']').next().unwrap_or("");
        if let Some((m, r)) = place.split_once('/')
            && let (Ok(m), Ok(r)) = (m.parse(), r.parse())
        {
            push(Ref::Room(m, r));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn x(s: &str) -> Exit {
        exit("north", &json!(s)).unwrap()
    }

    #[test]
    fn exits_in_every_form_nmr_writes() {
        assert!(exit("north", &json!("0")).is_none());
        assert!(exit("north", &json!(0)).is_none());
        let e = x("1/3");
        assert_eq!((e.target, e.kind.as_str()), (Some((1, 3)), "Normal"));
        assert!(e.refs.is_empty());
        let e = x("9/115 (Door [1000 picklocks/strength])");
        assert_eq!(e.target, Some((9, 115)));
        assert_eq!(e.kind, "Door [1000 picklocks/strength]");
        assert_eq!(x("12/55 (Item: 924)").refs, vec![Ref::Item(924)]);
        assert_eq!(
            x("12/77 (Key: 1124 [or 301 picklocks/strength])").refs,
            vec![Ref::Item(1124)]
        );
        assert_eq!(x("2/2554 (Ticket/Item: 924)").refs, vec![Ref::Item(924)]);
        assert_eq!(
            x("12/73 (Cast: pre-681, post-0)").refs,
            vec![Ref::Spell(681)]
        );
        assert_eq!(x("15/356 (Spell Trap: 905)").refs, vec![Ref::Spell(905)]);
        assert_eq!(x("16/2671 (Class: 13 OK, 0 NO)").refs, vec![Ref::Class(13)]);
        assert_eq!(
            x("7/1362 (Race: 13 OK, 2 NO)").refs,
            vec![Ref::Race(13), Ref::Race(2)]
        );
        let e = x("2/40 (Trap, 30 damage)");
        assert_eq!((e.kind.as_str(), e.refs.len()), ("Trap, 30 damage", 0));
        assert_eq!(
            x("1/522 (Alignment: Saint to Seedy)").kind,
            "Alignment: Saint to Seedy"
        );
        assert_eq!(x("1/167 (Hidden/Passable)").kind, "Hidden/Passable");
    }

    #[test]
    fn actions_have_no_target_but_keep_their_links() {
        let e = x("Action [on the E exit of this room]: use fork east, aim fork east (Item: 983)");
        assert_eq!(e.target, None);
        assert_eq!(e.refs, vec![Ref::Item(983)]);
        let e = x("Action#2 [on the N exit of room 15/477]: pull lever");
        assert_eq!(e.refs, vec![Ref::Room(15, 477)]);
    }

    #[test]
    fn lairs_and_placed_items() {
        let l = lair("(Max 2): 802,832,882,923,[29-13-13-2]").unwrap();
        assert_eq!(l.max, 2);
        assert_eq!(l.monsters, vec![802, 832, 882, 923]);
        assert_eq!(
            (l.group.as_str(), l.code.as_str()),
            ("29-13-13", "29-13-13-2")
        );
        assert!(lair("\0").is_none());
        assert_eq!(numbers("939,12,\0"), vec![939, 12]);
        assert!(numbers("\0").is_empty());
    }
}
