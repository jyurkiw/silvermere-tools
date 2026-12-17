//! The Map tab: rooms laid out flat on a grid, north up, as MudPlay's map draws them.
//!
//! This is MudPlay's layout (`Game/Map/BfsMapper.cs`) and the way its map control sorts
//! exits into lines (`Controls/MapControl.cs`), ported. A breadth-first walk from one room
//! places each room it reaches one cell over in the exit's direction, at the free cell where
//! the most of the room's exits line up. Up and down exits aren't followed: the map shows one
//! floor at a time, and marks the rooms with stairs. Where the world doesn't tile flat, the
//! room is dropped and the exit drawn as a stub, except for a straight path under a foreign
//! structure (a river under a bridge), which tunnels through. A second pass moves rooms to
//! cells that line up better, and when exits still bend, the walk is tried again from a few
//! central rooms and the layout that places the most rooms is kept.
//!
//! Each area is always laid out from the same room (its best-connected one), so the picture
//! doesn't change with the room asked for.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use serde_json::{Value, json};

use super::world::{Key, Room, World};

type Cell = (i32, i32);

/// The most cells a straight path may tunnel under a foreign structure.
const TUNNEL_MAX_CELLS: u32 = 4;
/// The furthest apart (in cells, either way) two connected rooms may be and still be joined
/// by a dashed line; past it, the exit is a stub.
const BRIDGE_MAX_CELLS: i32 = 4;
/// How many other rooms to start the walk from when the first layout bends exits.
const RETRY_ORIGINS: usize = 8;
/// The refining pass's limit; it settles in a few passes.
const REFINE_PASSES: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Dir {
    N,
    S,
    E,
    W,
    NE,
    NW,
    SE,
    SW,
    U,
    D,
}

impl Dir {
    /// In the order of a MudPlay set's exit columns.
    const ALL: [Dir; 10] = [
        Dir::N,
        Dir::S,
        Dir::E,
        Dir::W,
        Dir::NE,
        Dir::NW,
        Dir::SE,
        Dir::SW,
        Dir::U,
        Dir::D,
    ];
    const LETTERS: [&'static str; 10] = ["N", "S", "E", "W", "NE", "NW", "SE", "SW", "U", "D"];
    const NAMES: [&'static str; 10] = [
        "north",
        "south",
        "east",
        "west",
        "northeast",
        "northwest",
        "southeast",
        "southwest",
        "up",
        "down",
    ];

    fn ix(self) -> usize {
        Dir::ALL.iter().position(|&d| d == self).unwrap_or(0)
    }

    fn named(name: &str) -> Option<Dir> {
        Dir::NAMES
            .iter()
            .position(|&n| n == name)
            .map(|i| Dir::ALL[i])
    }

    fn lettered(s: &str) -> Option<Dir> {
        Dir::LETTERS
            .iter()
            .position(|&n| n.eq_ignore_ascii_case(s))
            .map(|i| Dir::ALL[i])
    }

    fn letter(self) -> &'static str {
        Dir::LETTERS[self.ix()]
    }

    /// The step on the grid; north is up (y grows southward). `None` for up and down.
    fn offset(self) -> Option<Cell> {
        Some(match self {
            Dir::N => (0, -1),
            Dir::S => (0, 1),
            Dir::E => (1, 0),
            Dir::W => (-1, 0),
            Dir::NE => (1, -1),
            Dir::NW => (-1, -1),
            Dir::SE => (1, 1),
            Dir::SW => (-1, 1),
            Dir::U | Dir::D => return None,
        })
    }

    fn opposite(self) -> Dir {
        match self {
            Dir::N => Dir::S,
            Dir::S => Dir::N,
            Dir::E => Dir::W,
            Dir::W => Dir::E,
            Dir::NE => Dir::SW,
            Dir::SW => Dir::NE,
            Dir::NW => Dir::SE,
            Dir::SE => Dir::NW,
            Dir::U => Dir::D,
            Dir::D => Dir::U,
        }
    }
}

/// An exit, with what the map needs to know about its kind.
#[derive(Debug, Clone)]
struct Link {
    dir: Dir,
    to: Key,
    /// `Trap, …` or `Spell Trap: …`
    trap: bool,
    /// `Text: go path, …`: a command, not a step
    text: bool,
    /// `Hidden`: found by searching
    hidden: bool,
    /// opened by an action somewhere (`Hidden, Needs N Actions`, `Hidden/Unknown`, or named
    /// by an `Action [on the N exit of …]`)
    action: bool,
    /// `Cast: pre-N, post-M` with a spell: a spell fires on the way through
    cast: bool,
    /// a cast exit whose far side can't walk back: a pocket the layout doesn't go into from
    /// outside (it would pour the pocket over the map that leads to it)
    pocket: bool,
}

impl Link {
    fn needs_action(&self) -> bool {
        self.action || self.text
    }
}

/// The rooms and their exits, as the layout reads them.
#[derive(Debug, Default)]
pub struct Graph {
    links: HashMap<Key, Vec<Link>>,
    /// The rooms in map and room order.
    order: Vec<Key>,
    /// room → (its component over walkable exits, its floor in it: up +1, down -1)
    plane: HashMap<Key, (usize, i32)>,
}

/// The number after `pat` in `s`.
fn number_after(s: &str, pat: &str) -> Option<i64> {
    let rest = &s[s.find(pat)? + pat.len()..];
    let end = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    rest[..end].parse().ok()
}

fn starts(s: &str, p: &str) -> bool {
    s.get(..p.len()).is_some_and(|h| h.eq_ignore_ascii_case(p))
}

/// The exit an action works on: `Action [on the E exit of this room]: …` or
/// `Action#2 [on the N exit of room 15/477]: …`.
fn action_target(kind: &str, here: Key) -> Option<(Key, Dir)> {
    if !starts(kind, "Action") {
        return None;
    }
    let rest = &kind[kind.find("[on the ")? + "[on the ".len()..];
    let (dir, rest) = rest.split_once(" exit of ")?;
    let dir = Dir::lettered(dir)?;
    let place = rest.split(']').next()?;
    if place == "this room" {
        return Some((here, dir));
    }
    let (m, r) = place.strip_prefix("room ")?.split_once('/')?;
    Some(((m.parse().ok()?, r.parse().ok()?), dir))
}

impl Graph {
    pub fn new(rooms: &[Room]) -> Graph {
        let known: HashSet<Key> = rooms.iter().map(|r| (r.map, r.room)).collect();
        let mut g = Graph::default();
        let mut acted: HashSet<(Key, Dir)> = HashSet::new();
        for r in rooms {
            let here = (r.map, r.room);
            g.order.push(here);
            let mut links = Vec::new();
            for e in &r.exits {
                let Some(to) = e.target else {
                    acted.extend(action_target(&e.kind, here));
                    continue;
                };
                let Some(dir) = Dir::named(e.dir) else {
                    continue;
                };
                if !known.contains(&to) {
                    continue;
                }
                let k = e.kind.as_str();
                let hidden_kind = starts(k, "Hidden");
                let after_hidden = if hidden_kind {
                    k[6..].trim_start_matches(['/', ' ', ','])
                } else {
                    ""
                };
                let passable = starts(after_hidden, "Passable") || starts(after_hidden, "Passage");
                let action = hidden_kind
                    && !passable
                    && ((k.contains("Needs") && k.contains("Action"))
                        || starts(after_hidden, "Unknown"));
                links.push(Link {
                    dir,
                    to,
                    trap: starts(k, "Trap") || starts(k, "Spell Trap"),
                    text: starts(k, "Text:"),
                    hidden: hidden_kind && !passable && !action,
                    action,
                    cast: starts(k, "Cast")
                        && (number_after(k, "pre-").unwrap_or(0) > 0
                            || number_after(k, "post-").unwrap_or(0) > 0),
                    pocket: false,
                });
            }
            g.links.insert(here, links);
        }
        for (room, dir) in acted {
            if let Some(l) = g
                .links
                .get_mut(&room)
                .and_then(|ls| ls.iter_mut().find(|l| l.dir == dir))
            {
                l.action = true;
            }
        }
        let pockets: Vec<(Key, usize)> = g
            .order
            .iter()
            .flat_map(|&k| {
                g.links[&k]
                    .iter()
                    .enumerate()
                    .filter(|(_, l)| l.cast)
                    .map(move |(i, _)| (k, i))
            })
            .filter(|&(k, i)| !g.reaches(g.links[&k][i].to, k, |_| true))
            .collect();
        for (k, i) in pockets {
            if let Some(l) = g.links.get_mut(&k).and_then(|ls| ls.get_mut(i)) {
                l.pocket = true;
            }
        }
        g.plane = g.planes();
        g
    }

    fn exits(&self, k: Key) -> &[Link] {
        self.links.get(&k).map_or(&[], Vec::as_slice)
    }

    fn has(&self, k: Key) -> bool {
        self.links.contains_key(&k)
    }

    fn exit(&self, k: Key, dir: Dir) -> Option<&Link> {
        self.exits(k).iter().find(|l| l.dir == dir)
    }

    fn planar_degree(&self, k: Key) -> usize {
        self.exits(k)
            .iter()
            .filter(|l| l.dir.offset().is_some())
            .count()
    }

    /// Whether `to` can be reached from `from` over the exits `walk` allows.
    fn reaches(&self, from: Key, to: Key, walk: impl Fn(&Link) -> bool) -> bool {
        if from == to {
            return true;
        }
        let mut seen = HashSet::from([from]);
        let mut queue = VecDeque::from([from]);
        while let Some(k) = queue.pop_front() {
            for l in self.exits(k).iter().filter(|l| walk(l)) {
                if l.to == to {
                    return true;
                }
                if seen.insert(l.to) {
                    queue.push_back(l.to);
                }
            }
        }
        false
    }

    /// Each room's component over the walkable exits (not text ones, which may be portals),
    /// and its floor in it, counting stairs.
    fn planes(&self) -> HashMap<Key, (usize, i32)> {
        let mut plane = HashMap::new();
        let mut component = 0;
        for &seed in &self.order {
            if plane.contains_key(&seed) {
                continue;
            }
            plane.insert(seed, (component, 0));
            let mut queue = VecDeque::from([seed]);
            while let Some(k) = queue.pop_front() {
                let floor = plane[&k].1;
                for l in self.exits(k).iter().filter(|l| !l.text) {
                    if plane.contains_key(&l.to) || !self.has(l.to) {
                        continue;
                    }
                    let df = match l.dir {
                        Dir::U => 1,
                        Dir::D => -1,
                        _ => 0,
                    };
                    plane.insert(l.to, (component, floor + df));
                    queue.push_back(l.to);
                }
            }
            component += 1;
        }
        plane
    }

    /// A text exit filed under a compass direction that leads to another floor the player
    /// can't walk to (a portal down to a crypt): following it would lay that floor over this
    /// one. A text exit between two halves of one floor (a shortcut path) is followed.
    fn cross_plane_text(&self, from: Key, to: Key) -> bool {
        let (Some(a), Some(b)) = (self.plane.get(&from), self.plane.get(&to)) else {
            return false;
        };
        a.0 == b.0 && a.1 != b.1 && !self.reaches(from, to, |l| !l.text)
    }

    /// Whether the layout walks `l` out of a room.
    fn followed(&self, from: Key, l: &Link) -> bool {
        l.dir.offset().is_some()
            && self.has(l.to)
            && !l.pocket
            && !(l.text && self.cross_plane_text(from, l.to))
    }
}

/// Where each room went.
#[derive(Debug, Clone, Default)]
struct Layout {
    pos: HashMap<Key, Cell>,
    /// The placed rooms in the order they were placed.
    order: Vec<Key>,
    at: HashMap<Cell, Key>,
}

/// How many of `room`'s exits would line up if it sat at `cell`.
fn score(g: &Graph, room: Key, cell: Cell, pos: &HashMap<Key, Cell>) -> usize {
    g.exits(room)
        .iter()
        .filter(|l| {
            l.dir
                .offset()
                .is_some_and(|(dx, dy)| pos.get(&l.to) == Some(&(cell.0 + dx, cell.1 + dy)))
        })
        .count()
}

/// The free cell for `room` where the most of its exits line up: the parent exit's cell
/// (`tentative`) or a cell one of its placed neighbours implies. `None` when every one of
/// them is taken.
fn best_cell(
    g: &Graph,
    room: Key,
    tentative: Cell,
    pos: &HashMap<Key, Cell>,
    at: &HashMap<Cell, Key>,
) -> Option<Cell> {
    let mut best = (!at.contains_key(&tentative)).then_some(tentative);
    let mut best_score = best.map_or(-1, |c| score(g, room, c, pos) as i64);
    for l in g.exits(room) {
        let (Some((dx, dy)), Some(nb)) = (l.dir.offset(), pos.get(&l.to)) else {
            continue;
        };
        let cell = (nb.0 - dx, nb.1 - dy);
        if cell == tentative || at.contains_key(&cell) {
            continue;
        }
        let s = score(g, room, cell, pos) as i64;
        if s > best_score {
            best_score = s;
            best = Some(cell);
        }
    }
    best
}

/// Whether a room that collided at `tentative` is a path passing under a foreign structure
/// (a river under a bridge), which tunnels through, rather than a fold of the world, which
/// is dropped: the path goes on straight into rooms not drawn yet, and the room in the way
/// isn't one it has a two-way exit with.
fn tunnels(g: &Graph, room: Key, entry: Dir, tentative: Cell, l: &Layout) -> bool {
    let Some(through) = g.exit(room, entry) else {
        return false;
    };
    if entry.offset().is_none() || l.pos.contains_key(&through.to) {
        return false;
    }
    let Some(&occupant) = l.at.get(&tentative) else {
        return false;
    };
    // an exit into the room in the way is fine one way (a drop off a bridge into the dock
    // below), but a two-way one makes it a neighbour: a fold
    let exits_into = g.exits(room).iter().any(|e| e.to == occupant);
    !(exits_into && (!g.has(occupant) || g.exits(occupant).iter().any(|b| b.to == room)))
}

/// One layout from `origin`.
fn lay_out(g: &Graph, origin: Key) -> Layout {
    let mut l = Layout::default();
    l.pos.insert(origin, (0, 0));
    l.at.insert((0, 0), origin);
    l.order.push(origin);
    // rooms tunnelled under: placed for the walk, never drawn; and how many cells of a run
    // each is into
    let mut covered: HashMap<Key, u32> = HashMap::new();
    let mut queue = VecDeque::from([origin]);
    while let Some(here) = queue.pop_front() {
        let xy = l.pos[&here];
        for e in g.exits(here) {
            if !g.followed(here, e) || l.pos.contains_key(&e.to) {
                continue;
            }
            let (dx, dy) = e.dir.offset().expect("followed exits are flat");
            let tentative = (xy.0 + dx, xy.1 + dy);
            match best_cell(g, e.to, tentative, &l.pos, &l.at) {
                Some(cell) => {
                    l.pos.insert(e.to, cell);
                    l.at.insert(cell, e.to);
                    l.order.push(e.to);
                    queue.push_back(e.to);
                }
                None => {
                    let run = covered.get(&here).copied().unwrap_or(0) + 1;
                    if run <= TUNNEL_MAX_CELLS && tunnels(g, e.to, e.dir, tentative, &l) {
                        l.pos.insert(e.to, tentative);
                        l.order.push(e.to);
                        covered.insert(e.to, run);
                        queue.push_back(e.to);
                    }
                }
            }
        }
    }
    refine(g, &mut l, origin, &covered);
    for c in covered.keys() {
        l.pos.remove(c);
    }
    l.order.retain(|k| !covered.contains_key(k));
    l
}

/// Moves rooms placed early, before their neighbours were, to cells where more of their
/// exits line up: to a free cell, or by swapping with another room when the two together
/// line up better. Every move lines up more exits, so it settles.
fn refine(g: &Graph, l: &mut Layout, origin: Key, covered: &HashMap<Key, u32>) {
    for _ in 0..REFINE_PASSES {
        let mut moved = false;
        for &room in &l.order.clone() {
            if room == origin || covered.contains_key(&room) {
                continue;
            }
            let current = l.pos[&room];
            let now = score(g, room, current, &l.pos);
            let mut free: Option<Cell> = None;
            let mut free_score = now;
            let mut swap: Option<(Key, Cell, usize)> = None;
            for e in g.exits(room) {
                let (Some((dx, dy)), Some(nb)) = (e.dir.offset(), l.pos.get(&e.to)) else {
                    continue;
                };
                let cell = (nb.0 - dx, nb.1 - dy);
                if cell == current {
                    continue;
                }
                if let Some(&other) = l.at.get(&cell) {
                    if other == room || other == origin || !g.has(other) {
                        continue;
                    }
                    let before = now + score(g, other, cell, &l.pos);
                    let after = score(g, room, cell, &l.pos) + score(g, other, current, &l.pos);
                    if after > before && swap.is_none_or(|s| after > s.2) {
                        swap = Some((other, cell, after));
                    }
                    continue;
                }
                let s = score(g, room, cell, &l.pos);
                if s > free_score {
                    free_score = s;
                    free = Some(cell);
                }
            }
            if let Some(cell) = free {
                l.at.remove(&current);
                l.pos.insert(room, cell);
                l.at.insert(cell, room);
                moved = true;
            } else if let Some((other, cell, _)) = swap {
                l.pos.insert(room, cell);
                l.pos.insert(other, current);
                l.at.insert(cell, room);
                l.at.insert(current, other);
                moved = true;
            }
        }
        if !moved {
            break;
        }
    }
}

/// A room's exits that don't reach their room on the next cell.
fn stubs_of(g: &Graph, l: &Layout, room: Key) -> usize {
    let c = l.pos[&room];
    g.exits(room)
        .iter()
        .filter(|e| {
            e.dir
                .offset()
                .is_some_and(|(dx, dy)| l.at.get(&(c.0 + dx, c.1 + dy)) != Some(&e.to))
        })
        .count()
}

fn stubs(g: &Graph, l: &Layout) -> usize {
    l.order.iter().map(|&k| stubs_of(g, l, k)).sum()
}

/// Where else to start the walk: the best-connected placed rooms first (a layout covers
/// more from a central room: from the edge, a side area's one doorway is reached at an
/// angle, collides, and everything behind it is lost), then the rooms with bent exits.
fn retry_origins(g: &Graph, l: &Layout, origin: Key) -> Vec<Key> {
    let mut central: Vec<(usize, Key)> = l
        .order
        .iter()
        .filter(|&&k| k != origin)
        .map(|&k| (g.planar_degree(k), k))
        .collect();
    central.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut bent: Vec<(usize, Key)> = l
        .order
        .iter()
        .filter(|&&k| k != origin)
        .map(|&k| (stubs_of(g, l, k), k))
        .filter(|&(s, _)| s > 0)
        .collect();
    bent.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut out = Vec::new();
    for k in central.into_iter().chain(bent).map(|(_, k)| k) {
        if out.len() == RETRY_ORIGINS {
            break;
        }
        if !out.contains(&k) {
            out.push(k);
        }
    }
    out
}

/// The best layout from `origin`: tried again from other rooms while exits bend, keeping the
/// one that places the most rooms, then the fewest bent exits.
fn best_layout(g: &Graph, origin: Key) -> (Layout, usize) {
    let mut best = lay_out(g, origin);
    let mut best_stubs = stubs(g, &best);
    if best_stubs == 0 {
        return (best, 0);
    }
    for start in retry_origins(g, &best, origin) {
        let other = lay_out(g, start);
        if !other.pos.contains_key(&origin) {
            continue;
        }
        let s = stubs(g, &other);
        let more = other.pos.len() > best.pos.len();
        if more || (other.pos.len() == best.pos.len() && s < best_stubs) {
            best = other;
            best_stubs = s;
            if s == 0 {
                break;
            }
        }
    }
    (best, best_stubs)
}

/// The rooms the layout of `room` could take in: those joined to it by exits it follows,
/// either way.
fn area(g: &Graph, room: Key) -> Vec<Key> {
    let mut back: HashMap<Key, Vec<Key>> = HashMap::new();
    for &k in &g.order {
        for e in g.exits(k).iter().filter(|e| g.followed(k, e)) {
            back.entry(e.to).or_default().push(k);
        }
    }
    let mut seen = HashSet::from([room]);
    let mut queue = VecDeque::from([room]);
    let mut out = vec![room];
    while let Some(k) = queue.pop_front() {
        let fwd = g.exits(k).iter().filter(|e| g.followed(k, e)).map(|e| e.to);
        let bwd = back.get(&k).into_iter().flatten().copied();
        for n in fwd.chain(bwd).collect::<Vec<_>>() {
            if seen.insert(n) {
                out.push(n);
                queue.push_back(n);
            }
        }
    }
    out
}

/// The room an area is always laid out from: its best-connected room, then the lowest.
fn anchor(g: &Graph, room: Key) -> Key {
    area(g, room)
        .into_iter()
        .max_by(|&a, &b| g.planar_degree(a).cmp(&g.planar_degree(b)).then(b.cmp(&a)))
        .unwrap_or(room)
}

/// One line between two rooms, or a stub out of one, in grid cells.
fn connectors(g: &Graph, l: &Layout) -> Vec<Value> {
    let mut drawn: HashSet<(Cell, Cell)> = HashSet::new();
    let mut out = Vec::new();
    let exit_at = |cell: Cell, dir: Dir| l.at.get(&cell).and_then(|&k| g.exit(k, dir));
    for &room in &l.order {
        let src = l.pos[&room];
        for e in g.exits(room) {
            let Some((dx, dy)) = e.dir.offset() else {
                continue;
            };
            let expected = (src.0 + dx, src.1 + dy);
            let placed = l.pos.get(&e.to).copied();
            let far = placed.unwrap_or(expected);
            let pair = if src <= far { (src, far) } else { (far, src) };
            if !drawn.insert(pair) {
                continue;
            }
            let back = exit_at(far, e.dir.opposite());
            let one_way = g.has(e.to) && !g.exits(e.to).iter().any(|b| b.to == room);
            let action = e.needs_action() || back.is_some_and(Link::needs_action);
            let hidden = !action && (e.hidden || back.is_some_and(|b| b.hidden));
            let kind = match placed {
                None => "stub",
                Some(c) if c == expected => "adjacent",
                Some(c) if (c.0 - src.0).abs().max((c.1 - src.1).abs()) <= BRIDGE_MAX_CELLS => {
                    "bridge"
                }
                Some(_) => "stub",
            };
            let far = if kind == "stub" { expected } else { far };
            out.push(json!({
                "a": [src.0, src.1],
                "b": [far.0, far.1],
                "dir": e.dir.letter(),
                "kind": kind,
                "trap_a": e.trap,
                "trap_b": back.is_some_and(|b| b.trap),
                "action": action,
                "hidden": hidden,
                "spell": e.cast || back.is_some_and(|b| b.cast),
                "one_way": one_way,
            }));
        }
    }
    out
}

/// The layout from `origin`, as the page draws it.
fn layout_view(w: &World, g: &Graph, origin: Key) -> Value {
    let (l, stubs) = best_layout(g, origin);
    let rooms: Vec<Value> = l
        .order
        .iter()
        .filter_map(|&k| {
            let r = &w.rooms[*w.room_ix.get(&k)?];
            let c = l.pos[&k];
            let has = |d: Dir| g.exit(k, d).is_some();
            // the exits that leave what's drawn: up, down, onto another map, or to a room this
            // layout couldn't take in
            let off: Vec<Value> = r
                .exits
                .iter()
                .filter_map(|e| {
                    let to = e.target?;
                    let dir = Dir::named(e.dir)?;
                    let away = dir.offset().is_none() || to.0 != k.0 || !l.pos.contains_key(&to);
                    let name = &w.rooms[*w.room_ix.get(&to)?].name;
                    away.then(|| json!({"dir": e.dir, "map": to.0, "room": to.1, "name": name}))
                })
                .collect();
            Some(json!({
                "off": off,
                "map": k.0,
                "room": k.1,
                "x": c.0,
                "y": c.1,
                "name": r.name,
                "lair": r.lair.is_some(),
                "shop": r.shop != 0,
                "spell": r.spell != 0,
                "npc": r.npc != 0,
                "up": has(Dir::U),
                "down": has(Dir::D),
            }))
        })
        .collect();
    json!({
        "origin": {"map": origin.0, "room": origin.1},
        "stubs": stubs,
        "rooms": rooms,
        "links": connectors(g, &l),
    })
}

impl World {
    /// The rooms and exits the map lays out, made once per snapshot.
    pub fn graph(&self) -> &Graph {
        self.map_graph.get_or_init(|| Graph::new(&self.rooms))
    }

    /// The map around `room`: its floor of its area laid out, with `room` as the focus.
    pub fn map_at(&self, room: Key) -> Option<Value> {
        self.room_ix.get(&room)?;
        let g = self.graph();
        let mut origin = anchor(g, room);
        let mut v = self.cached_layout(g, origin);
        let placed = |v: &Value| {
            v["rooms"]
                .as_array()
                .is_some_and(|rs| rs.iter().any(|r| r["map"] == room.0 && r["room"] == room.1))
        };
        if !placed(&v) {
            // reached only one way, or dropped in a fold: lay it out from itself
            origin = room;
            v = self.cached_layout(g, origin);
        }
        let mut v = (*v).clone();
        v["focus"] = json!({"map": room.0, "room": room.1});
        Some(v)
    }

    /// The map of map `map`: around its best-connected room.
    pub fn map_of(&self, map: i64) -> Option<Value> {
        let g = self.graph();
        let room = self
            .maps
            .get(&map)?
            .iter()
            .map(|&i| (self.rooms[i].map, self.rooms[i].room))
            .max_by(|&a, &b| g.planar_degree(a).cmp(&g.planar_degree(b)).then(b.cmp(&a)))?;
        self.map_at(room)
    }

    fn cached_layout(&self, g: &Graph, origin: Key) -> Arc<Value> {
        if let Some(v) = self.map_layouts.lock().expect("not poisoned").get(&origin) {
            return v.clone();
        }
        let v = Arc::new(layout_view(self, g, origin));
        self.map_layouts
            .lock()
            .expect("not poisoned")
            .insert(origin, v.clone());
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::web::mudset::Exit;

    /// A room with exits given as (direction name, target, kind).
    fn room(map: i64, n: i64, exits: &[(&'static str, Option<Key>, &str)]) -> Room {
        Room {
            map,
            room: n,
            name: format!("room {n}"),
            light: 0,
            shop: 0,
            npc: 0,
            cmd: 0,
            spell: 0,
            delay: 0,
            placed: Vec::new(),
            lair: None,
            exits: exits
                .iter()
                .map(|&(dir, target, kind)| Exit {
                    dir,
                    target,
                    kind: kind.to_string(),
                    refs: Vec::new(),
                })
                .collect(),
            db: None,
        }
    }

    fn two_way(
        a: i64,
        dir: &'static str,
        b: i64,
        back: &'static str,
    ) -> [(i64, &'static str, i64); 2] {
        [(a, dir, b), (b, back, a)]
    }

    /// Rooms on map 1 from (room, direction, room) exits, all "Normal".
    fn world(links: &[(i64, &'static str, i64)]) -> Vec<Room> {
        let mut ids: Vec<i64> = links.iter().flat_map(|&(a, _, b)| [a, b]).collect();
        ids.sort_unstable();
        ids.dedup();
        ids.iter()
            .map(|&n| {
                let exits: Vec<_> = links
                    .iter()
                    .filter(|l| l.0 == n)
                    .map(|&(_, d, b)| (d, Some((1, b)), "Normal"))
                    .collect();
                room(1, n, &exits)
            })
            .collect()
    }

    fn cells(g: &Graph, origin: i64) -> HashMap<i64, Cell> {
        let (l, _) = best_layout(g, (1, origin));
        let o = l.pos[&(1, origin)];
        l.pos
            .iter()
            .map(|(k, c)| (k.1, (c.0 - o.0, c.1 - o.1)))
            .collect()
    }

    #[test]
    fn a_square_lies_flat_with_north_up() {
        // 1 2
        // 3 4
        let mut links = Vec::new();
        links.extend(two_way(1, "east", 2, "west"));
        links.extend(two_way(3, "east", 4, "west"));
        links.extend(two_way(1, "south", 3, "north"));
        links.extend(two_way(2, "south", 4, "north"));
        let g = Graph::new(&world(&links));
        let c = cells(&g, 1);
        assert_eq!(c[&2], (1, 0));
        assert_eq!(c[&3], (0, 1));
        assert_eq!(c[&4], (1, 1));
        let (l, stubs) = best_layout(&g, (1, 1));
        assert_eq!(stubs, 0);
        let lines = connectors(&g, &l);
        assert_eq!(lines.len(), 4, "each two-way exit is drawn once");
        assert!(
            lines
                .iter()
                .all(|x| x["kind"] == "adjacent" && x["one_way"] == false)
        );
    }

    #[test]
    fn up_and_down_stay_off_the_floor() {
        let mut links = Vec::new();
        links.extend(two_way(1, "east", 2, "west"));
        links.extend(two_way(2, "up", 3, "down"));
        let g = Graph::new(&world(&links));
        let c = cells(&g, 1);
        assert_eq!(c.len(), 2, "the room upstairs is on another floor");
        assert!(connectors(&g, &best_layout(&g, (1, 1)).0).len() == 1);
    }

    #[test]
    fn a_fold_is_dropped_to_a_stub_not_stacked() {
        // 1 east to 2, 2 south to 3, 3 west to 4, 4 north to 5: 5 wants 1's cell
        let mut links = Vec::new();
        links.extend(two_way(1, "east", 2, "west"));
        links.extend(two_way(2, "south", 3, "north"));
        links.extend(two_way(3, "west", 4, "east"));
        links.extend(two_way(4, "north", 5, "south"));
        let g = Graph::new(&world(&links));
        let (l, _) = best_layout(&g, (1, 1));
        let mut seen = HashSet::new();
        assert!(
            l.pos.values().all(|c| seen.insert(*c)),
            "no two rooms on one cell"
        );
        assert_eq!(l.pos.len(), l.at.len());
    }

    #[test]
    fn one_way_exits_and_their_kinds() {
        let rooms = vec![
            room(
                1,
                1,
                &[
                    ("east", Some((1, 2)), "Trap, 30 damage"),
                    ("south", Some((1, 3)), "Cast: pre-0, post-12"),
                    ("north", Some((1, 4)), "Hidden"),
                    (
                        "west",
                        None,
                        "Action [on the W exit of room 1/5]: pull lever",
                    ),
                ],
            ),
            room(1, 2, &[("west", Some((1, 1)), "Normal")]),
            room(1, 3, &[]),
            room(1, 4, &[("south", Some((1, 1)), "Normal")]),
            room(1, 5, &[("west", Some((1, 6)), "Normal")]),
            room(1, 6, &[("east", Some((1, 5)), "Normal")]),
        ];
        let g = Graph::new(&rooms);
        assert!(g.exit((1, 5), Dir::W).unwrap().action, "the lever's exit");
        assert!(
            g.exit((1, 1), Dir::S).unwrap().pocket,
            "3 can't get back to 1"
        );
        let (l, _) = best_layout(&g, (1, 1));
        assert!(
            !l.pos.contains_key(&(1, 3)),
            "a pocket isn't laid out from outside"
        );
        let lines = connectors(&g, &l);
        let line = |d: &str| {
            lines
                .iter()
                .find(|x| x["a"] == json!([0, 0]) && x["dir"] == d)
                .unwrap()
        };
        assert_eq!(
            (line("E")["trap_a"].clone(), line("E")["trap_b"].clone()),
            (json!(true), json!(false))
        );
        assert_eq!(line("S")["kind"], "stub");
        assert_eq!(line("S")["spell"], true);
        assert_eq!(line("S")["one_way"], true);
        assert_eq!(line("N")["hidden"], true);
    }

    #[test]
    fn a_path_tunnels_under_a_bridge() {
        // a river 10-11-12-13 runs east; a bridge 20-21-22 runs south over 11's cell
        // without any exit to the river
        let mut links = Vec::new();
        links.extend(two_way(20, "south", 21, "north"));
        links.extend(two_way(21, "south", 22, "north"));
        links.extend(two_way(20, "southwest", 10, "northeast"));
        links.extend(two_way(10, "east", 11, "west"));
        links.extend(two_way(11, "east", 12, "west"));
        links.extend(two_way(12, "east", 13, "west"));
        let g = Graph::new(&world(&links));
        let c = cells(&g, 20);
        assert_eq!(c[&21], (0, 1));
        assert!(
            !c.contains_key(&11),
            "the river under the bridge isn't drawn"
        );
        assert_eq!(c[&12], (1, 1), "the river goes on past the bridge");
        assert_eq!(c[&13], (2, 1));
    }

    #[test]
    fn every_room_of_an_area_is_laid_out_from_the_same_room() {
        let mut links = Vec::new();
        links.extend(two_way(1, "east", 2, "west"));
        links.extend(two_way(2, "east", 3, "west"));
        links.extend(two_way(2, "south", 4, "north"));
        let g = Graph::new(&world(&links));
        assert_eq!(anchor(&g, (1, 1)), (1, 2));
        assert_eq!(anchor(&g, (1, 4)), (1, 2));
    }
}
