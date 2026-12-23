//! The world snapshot the web page is served from: the content tables in memory, one room
//! model (from a MudPlay set, or else the database), and the cross-reference index: which
//! shops sell an item, which monsters drop it, which lairs make a monster, which rooms lead
//! to a room.
//!
//! A snapshot is built whole and never changed; a reload builds a new one and swaps it in.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use silvermere_types::names::EXIT_TYPES;

use super::mudset::{DIRECTIONS, Exit, Lair, Ref, Set};
use super::raw::Table;
use crate::Result;
use crate::db::Db;
use crate::lookup::named;

/// A room's place: (map, room).
pub type Key = (i64, i64);

/// The room type of a Lair.
const ROOM_LAIR: i64 = 3;

/// A room, from the set or the database.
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
    /// Its row in the database's `rooms`, if it has one.
    pub db: Option<usize>,
}

/// Where a monster carries an item.
#[derive(Debug, Clone, Copy)]
pub enum Carry {
    /// In an item slot, with this percent chance.
    Slot(i64),
    /// Its weapon.
    Weapon,
    /// Its worn item.
    Worn,
}

/// What a script text block belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Owner {
    /// A room's commands.
    Room(Key),
    /// An item's text.
    Item(i64),
    /// A monster's talk.
    Monster(i64),
    /// A spell's "Trigger Text Block".
    Spell(i64),
}

/// A script clause: its word, lower case, and its numbers.
type Clause = (String, Vec<i64>);

/// A script clause's word and numbers.
fn clause(c: &str) -> Clause {
    let mut words = c.split_whitespace();
    let verb = words.next().unwrap_or("").to_ascii_lowercase();
    (verb, words.filter_map(|w| w.parse().ok()).collect())
}

/// A script line: the phrase before the first `:` and its clauses.
fn script_line(line: &str) -> Option<(&str, Vec<Clause>)> {
    let mut parts = line.split(':');
    let phrase = parts.next()?.trim();
    if phrase.is_empty() {
        return None;
    }
    Some((phrase, parts.map(clause).collect()))
}

/// The block a clause goes on in: `text N` and `random N` (a table whose lines start with
/// a roll), `checkspell S N`.
fn script_jump(verb: &str, args: &[i64]) -> Option<i64> {
    match verb {
        "text" | "random" => args.first(),
        "checkspell" => args.get(1),
        _ => None,
    }
    .copied()
    .filter(|&b| b != 0)
}

/// What a script names: a spell (cast or taught) or a monster (summoned).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Thing {
    Spell,
    Monster,
}

/// A script's effect: the thing, its number, and what the script does with it.
pub type Effect = (Thing, i64, &'static str);

/// What a clause does: `cast N` casts spell N, `learnspell N` teaches it, `summon N`
/// summons monster N.
fn script_effect(verb: &str, args: &[i64]) -> Option<Effect> {
    let (thing, what) = match verb {
        "cast" => (Thing::Spell, "casts it"),
        "learnspell" => (Thing::Spell, "teaches it"),
        "summon" => (Thing::Monster, "summons it"),
        _ => return None,
    };
    args.first().map(|&n| (thing, n, what))
}

/// The ability that runs a text block: "Trigger Text Block".
const ABILITY_TEXT_BLOCK: i64 = 148;
/// The ability that summons a monster: "Summon Creature".
pub const ABILITY_SUMMON: i64 = 12;

/// The cross-reference index.
#[derive(Debug, Default)]
pub struct Xref {
    /// item → its `shop_items` rows
    pub item_shops: HashMap<i64, Vec<usize>>,
    /// item → (monster, how)
    pub item_drops: HashMap<i64, Vec<(i64, Carry)>>,
    /// item → rooms it's placed in
    pub item_placed: HashMap<i64, Vec<Key>>,
    /// item → its `room_floor_items` rows (live)
    pub item_floor: HashMap<i64, Vec<usize>>,
    /// item → exits that name it (keys, tickets, items used on an exit)
    pub item_exits: HashMap<i64, Vec<(Key, &'static str)>>,
    /// spell → exits that name it
    pub spell_exits: HashMap<i64, Vec<(Key, &'static str)>>,
    /// (spell or monster) → the scripts (text blocks) that cast, teach or summon it:
    /// whose, and how
    pub scripts: HashMap<(Thing, i64), Vec<(Owner, String)>>,
    /// The spells something uses: a class learns it, or a monster, item, spell, room,
    /// exit or script names it (what a spell page lists). The rest are orphans.
    pub spells_used: std::collections::HashSet<i64>,
    /// The monsters the game can bring in: a lair or a room spawns it, it's a room's own
    /// monster or NPC, or a "Summon Creature" ability or a script summons it. The rest are
    /// orphans.
    pub monsters_used: std::collections::HashSet<i64>,
    /// monster → lairs that make it
    pub monster_lairs: HashMap<i64, Vec<Key>>,
    /// monster → rooms it's the NPC of
    pub monster_npc: HashMap<i64, Vec<Key>>,
    /// shop → rooms it's in
    pub shop_rooms: HashMap<i64, Vec<Key>>,
    /// room → (room with an exit to it, the exit's direction)
    pub linked_from: HashMap<Key, Vec<(Key, &'static str)>>,
    /// room → its `active_monsters` rows (live)
    pub active_in: HashMap<Key, Vec<usize>>,
    /// monster → its `active_monsters` rows (live)
    pub active_of: HashMap<i64, Vec<usize>>,
}

/// The rows of the character tables, by character (or account).
#[derive(Debug, Default)]
pub struct CharacterRows {
    pub ix: HashMap<i64, usize>,
    pub inventory: HashMap<i64, Vec<usize>>,
    pub keys: HashMap<i64, Vec<usize>>,
    pub spellbook: HashMap<i64, Vec<usize>>,
    pub worn: HashMap<i64, Vec<usize>>,
    pub trail: HashMap<i64, Vec<usize>>,
    pub abilities: HashMap<i64, Vec<usize>>,
    pub spells_cast: HashMap<i64, Vec<usize>>,
    /// account → its `bank_books` rows
    pub banks: HashMap<i64, Vec<usize>>,
    /// account → its `character_descriptions` row
    pub descriptions: HashMap<i64, usize>,
}

/// The snapshot.
#[derive(Debug, Default)]
pub struct World {
    /// When it was read, Unix seconds.
    pub loaded_at: u64,
    /// Which database, without credentials.
    pub source: String,
    /// The MudPlay set the rooms came from, if any (its folder and `Info.json`).
    pub set: Option<(String, serde_json::Value)>,
    /// Why no set was used, when one was asked for and couldn't be read.
    pub set_error: Option<String>,
    /// The help topics of `WCCMMHLP.MSG`: their words and text (a template, as the server
    /// keeps it), in file order.
    pub help: Vec<(String, String)>,
    /// Why there's no help, when an assets folder was given.
    pub help_error: Option<String>,
    /// `Lairs.json` records by group.
    pub lair_groups: HashMap<String, serde_json::Value>,

    pub items: Table,
    pub item_abilities: Table,
    pub item_classes: Table,
    pub item_races: Table,
    pub item_negates: Table,
    pub item_ownership: Table,
    pub monsters: Table,
    pub monster_abilities: Table,
    pub monster_attacks: Table,
    pub monster_items: Table,
    pub monster_spells: Table,
    pub monster_state: Table,
    pub class_abilities: Table,
    pub spell_abilities: Table,
    pub race_abilities: Table,
    pub spells: Table,
    pub classes: Table,
    pub races: Table,
    pub shops: Table,
    pub shop_items: Table,
    pub shop_stock: Table,
    pub db_rooms: Table,
    pub room_exits: Table,
    pub room_placed: Table,
    pub room_state: Table,
    pub room_floor: Table,
    pub active_monsters: Table,
    pub messages: Table,
    pub characters: Table,
    pub character_inventory: Table,
    pub character_keys: Table,
    pub character_spellbook: Table,
    pub character_worn: Table,
    pub character_trail: Table,
    pub character_abilities: Table,
    pub character_spells_cast: Table,
    pub character_descriptions: Table,
    pub character_registries: Table,
    pub bank_books: Table,
    pub gangs: Table,
    /// gang (lower case) → the gang house its members hold the deed of (`GH_*` code)
    pub gang_houses: HashMap<String, i64>,
    pub help_topics: Table,
    pub actions: Table,
    pub action_texts: Table,

    pub item_ix: HashMap<i64, usize>,
    pub monster_ix: HashMap<i64, usize>,
    pub spell_ix: HashMap<i64, usize>,
    pub class_ix: HashMap<i64, usize>,
    pub race_ix: HashMap<i64, usize>,
    pub shop_ix: HashMap<i64, usize>,
    pub help_ix: HashMap<i64, usize>,
    pub action_ix: HashMap<i64, usize>,
    /// action → its `action_texts` rows, by slot
    pub action_texts_of: HashMap<i64, Vec<usize>>,
    pub message_ix: HashMap<i64, usize>,
    pub monster_state_ix: HashMap<i64, usize>,
    pub class_abilities_of: HashMap<i64, Vec<usize>>,
    pub spell_abilities_of: HashMap<i64, Vec<usize>>,
    pub race_abilities_of: HashMap<i64, Vec<usize>>,
    /// class → its `item_classes` rows (the items only it, and others listed, may use)
    pub items_of_class: HashMap<i64, Vec<usize>>,
    /// race → its `item_races` rows
    pub items_of_race: HashMap<i64, Vec<usize>>,
    pub room_state_ix: HashMap<i64, usize>,
    /// `rooms.id` → its place
    pub room_id: HashMap<i64, Key>,
    /// The text blocks, their parts joined.
    pub texts: HashMap<i64, String>,

    pub item_abilities_of: HashMap<i64, Vec<usize>>,
    pub item_classes_of: HashMap<i64, Vec<usize>>,
    pub item_races_of: HashMap<i64, Vec<usize>>,
    pub item_negates_of: HashMap<i64, Vec<usize>>,
    pub item_owners_of: HashMap<i64, Vec<usize>>,
    /// character → its rows of each `character_*` table (inventory, keys, spellbook, worn,
    /// trail, abilities, spells in effect), and of `bank_books` by account
    pub character_rows: CharacterRows,
    pub monster_abilities_of: HashMap<i64, Vec<usize>>,
    pub monster_attacks_of: HashMap<i64, Vec<usize>>,
    pub monster_items_of: HashMap<i64, Vec<usize>>,
    pub monster_spells_of: HashMap<i64, Vec<usize>>,
    pub shop_items_of: HashMap<i64, Vec<usize>>,
    /// (shop, slot) → stock
    pub stock: HashMap<(i64, i64), i64>,
    /// `rooms.id` → its `room_floor_items` rows
    pub floor_of: HashMap<i64, Vec<usize>>,
    /// `rooms.id` → its `room_exits` rows
    pub exits_of: HashMap<i64, Vec<usize>>,

    /// The rooms shown, by map then room.
    pub rooms: Vec<Room>,
    pub room_ix: HashMap<Key, usize>,
    /// map → its rooms' indexes into `rooms`, in room order
    pub maps: BTreeMap<i64, Vec<usize>>,

    pub xref: Xref,

    /// The build this was read from (`web_build`'s row), and the site's tables about the
    /// packs: the packs, where each record a pack touched came from, and those records
    /// before and after.
    pub build: Table,
    pub web_packs: Table,
    pub web_origins: Table,
    pub web_before: Table,
    /// The lairs the packs' scripts fill.
    pub web_lairs: Table,
    /// The spells the packs' scripts cast for monsters.
    pub web_casts: Table,
    /// The names the packs give maps.
    pub web_maps: Table,

    /// The Map tab's graph of the rooms, made when first asked for.
    pub map_graph: std::sync::OnceLock<super::map::Graph>,
    /// The Map tab's layouts, by the room each was laid out from.
    pub map_layouts: std::sync::Mutex<HashMap<Key, std::sync::Arc<serde_json::Value>>>,
}

impl World {
    /// Reads the world from `db`, with the rooms from the set in `set` and the help from the
    /// assets folder `assets`, if given.
    pub async fn load(
        db: &Db,
        source: String,
        set: Option<&Path>,
        assets: Option<&Path>,
    ) -> Result<Self> {
        let t = |name: &'static str, order: &'static str| Table::load(db, name, order);
        let mut w = World {
            loaded_at: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs()),
            source,
            items: t("items", "number").await?,
            item_abilities: t("item_abilities", "item, slot").await?,
            item_classes: t("item_classes", "item, slot").await?,
            item_races: t("item_races", "item, slot").await?,
            item_negates: t("item_negates", "item, slot").await?,
            item_ownership: t("item_ownership", "id").await?,
            monsters: t("monsters", "number").await?,
            monster_abilities: t("monster_abilities", "monster, slot").await?,
            monster_attacks: t("monster_attacks", "monster, slot").await?,
            monster_items: t("monster_items", "monster, slot").await?,
            monster_spells: t("monster_spells", "monster, slot").await?,
            monster_state: t("monster_state", "monster_id").await?,
            class_abilities: t("class_abilities", "class, slot").await?,
            spell_abilities: t("spell_abilities", "spell, slot").await?,
            race_abilities: t("race_abilities", "race, slot").await?,
            spells: t("spells", "number").await?,
            classes: t("classes", "number").await?,
            races: t("races", "number").await?,
            shops: t("shops", "number").await?,
            shop_items: t("shop_items", "shop, slot").await?,
            shop_stock: t("shop_stock", "shop_id, slot").await?,
            db_rooms: t("rooms", "map, room").await?,
            room_exits: t("room_exits", "room_id, slot").await?,
            room_placed: t("room_placed_items", "room_id, slot").await?,
            room_state: t("room_state", "room_id").await?,
            room_floor: t("room_floor_items", "room_id, hidden, slot").await?,
            active_monsters: t("active_monsters", "number").await?,
            messages: t("messages", "number").await?,
            characters: t("characters", "id").await?,
            character_inventory: t("character_inventory", "character_id, slot").await?,
            character_keys: t("character_keys", "character_id, slot").await?,
            character_spellbook: t("character_spellbook", "character_id, slot").await?,
            character_worn: t("character_worn", "character_id, slot").await?,
            character_trail: t("character_trail", "character_id, slot").await?,
            character_abilities: t("character_abilities", "character_id, slot").await?,
            character_spells_cast: t("character_spells_cast", "character_id, slot").await?,
            character_descriptions: t("character_descriptions", "account_id").await?,
            character_registries: t("character_registries", "firstname").await?,
            bank_books: t("bank_books", "account_id, bank").await?,
            gangs: t("gangs", "id").await?,
            help_topics: t("help_topics", "id").await?,
            actions: t("actions", "id").await?,
            action_texts: t("action_texts", "action_id, slot").await?,
            build: t("web_build", "built_at").await?,
            web_packs: t("web_packs", "load_order").await?,
            web_origins: t("web_origins", "seq").await?,
            web_before: t("web_before", "kind, \"key\"").await?,
            // a build an older smt made has none, and is served when a new one fails
            web_lairs: t("web_lairs", "map, room").await.unwrap_or_default(),
            web_casts: t("web_casts", "seq").await.unwrap_or_default(),
            web_maps: t("web_maps", "map").await.unwrap_or_default(),
            ..World::default()
        };
        let blocks = t("text_blocks", "number, part").await?;
        for r in blocks.iter() {
            w.texts
                .entry(r.i("number"))
                .or_default()
                .push_str(r.s("text"));
        }
        w.index();
        w.gang_houses = w.deed_holders(&w.character_inventory);
        if let Some(dir) = assets {
            match load_help(dir) {
                Ok(h) => w.help = h,
                Err(e) => w.help_error = Some(e),
            }
        }
        let set = match set {
            Some(dir) => match Set::load(dir) {
                Ok(s) => Some(s),
                Err(e) => {
                    w.set_error = Some(e.to_string());
                    None
                }
            },
            None => None,
        };
        match set {
            Some(s) => w.rooms_from_set(s),
            None => w.rooms_from_db(),
        }
        w.scripted_lairs();
        w.cross_reference();
        Ok(w)
    }

    fn index(&mut self) {
        self.item_ix = self.items.by("number");
        self.monster_ix = self.monsters.by("number");
        self.spell_ix = self.spells.by("number");
        self.class_ix = self.classes.by("number");
        self.race_ix = self.races.by("number");
        self.shop_ix = self.shops.by("number");
        self.help_ix = self.help_topics.by("id");
        self.action_ix = self.actions.by("id");
        self.action_texts_of = self.action_texts.group("action_id");
        self.message_ix = self.messages.by("number");
        self.monster_state_ix = self.monster_state.by("monster_id");
        self.class_abilities_of = self.class_abilities.group("class");
        self.spell_abilities_of = self.spell_abilities.group("spell");
        self.race_abilities_of = self.race_abilities.group("race");
        self.items_of_class = self.item_classes.group("class");
        self.items_of_race = self.item_races.group("race");
        self.room_state_ix = self.room_state.by("room_id");
        self.room_id = self
            .db_rooms
            .iter()
            .map(|r| (r.i("id"), (r.i("map"), r.i("room"))))
            .collect();
        self.item_abilities_of = self.item_abilities.group("item");
        self.item_classes_of = self.item_classes.group("item");
        self.item_races_of = self.item_races.group("item");
        self.item_negates_of = self.item_negates.group("item");
        self.item_owners_of = self.item_ownership.group("itemnum");
        self.character_rows = CharacterRows {
            ix: self.characters.by("id"),
            inventory: self.character_inventory.group("character_id"),
            keys: self.character_keys.group("character_id"),
            spellbook: self.character_spellbook.group("character_id"),
            worn: self.character_worn.group("character_id"),
            trail: self.character_trail.group("character_id"),
            abilities: self.character_abilities.group("character_id"),
            spells_cast: self.character_spells_cast.group("character_id"),
            banks: self.bank_books.group("account_id"),
            descriptions: self.character_descriptions.by("account_id"),
        };
        self.monster_abilities_of = self.monster_abilities.group("monster");
        self.monster_attacks_of = self.monster_attacks.group("monster");
        self.monster_items_of = self.monster_items.group("monster");
        self.monster_spells_of = self.monster_spells.group("monster");
        self.shop_items_of = self.shop_items.group("shop");
        self.floor_of = self.room_floor.group("room_id");
        self.exits_of = self.room_exits.group("room_id");
        self.stock = self
            .shop_stock
            .iter()
            .map(|r| ((r.i("shop_id"), r.i("slot")), r.i("qty")))
            .collect();
    }

    /// The database's row of each place.
    fn db_room_ix(&self) -> HashMap<Key, usize> {
        (0..self.db_rooms.len())
            .map(|i| {
                let r = self.db_rooms.row(i);
                ((r.i("map"), r.i("room")), i)
            })
            .collect()
    }

    /// The rooms from a MudPlay set, without the mods' rooms: a room the database doesn't
    /// have is a mod's, and so is an exit to one.
    fn rooms_from_set(&mut self, set: Set) {
        let db = self.db_room_ix();
        for mut r in set.rooms {
            let key = (r.map, r.room);
            let Some(&row) = db.get(&key) else { continue };
            r.exits
                .retain(|e| e.target.is_none_or(|t| db.contains_key(&t)));
            self.rooms.push(Room {
                map: r.map,
                room: r.room,
                name: r.name,
                light: r.light,
                shop: r.shop,
                npc: r.npc,
                cmd: r.cmd,
                spell: r.spell,
                delay: r.delay,
                placed: r.placed,
                lair: r.lair,
                exits: r.exits,
                db: Some(row),
            });
        }
        self.rooms.sort_by_key(|r| (r.map, r.room));
        self.lair_groups = set.lairs;
        self.set = Some((set.path, set.info));
        self.index_rooms();
    }

    /// The rooms from the database, for when there's no set.
    fn rooms_from_db(&mut self) {
        let exits = self.room_exits.group("room_id");
        let placed = self.room_placed.group("room_id");
        let mut rooms = Vec::with_capacity(self.db_rooms.len());
        for (i, r) in self.db_rooms.iter().enumerate() {
            let (map, id) = (r.i("map"), r.i("id"));
            let exits = exits
                .get(&id)
                .into_iter()
                .flatten()
                .filter_map(|&x| {
                    let e = self.room_exits.row(x);
                    let dir = DIRECTIONS.get(usize::try_from(e.i("slot")).ok()?)?.1;
                    let kind_code = e.i("exit_type");
                    let par1 = e.i("par1");
                    let mut kind = named(EXIT_TYPES, kind_code);
                    let params: Vec<String> = ["par1", "par2", "par3", "par4"]
                        .iter()
                        .map(|p| e.i(p))
                        .filter(|&v| v != 0)
                        .map(|v| v.to_string())
                        .collect();
                    if kind_code != 0 && !params.is_empty() {
                        kind = format!("{kind} ({})", params.join(", "));
                    }
                    // Key, Item, Ticket: the first parameter is the item
                    let refs = if matches!(kind_code, 2 | 3 | 17) && par1 != 0 {
                        vec![Ref::Item(par1)]
                    } else {
                        Vec::new()
                    };
                    Some(Exit {
                        dir,
                        target: Some((map, e.i("target"))),
                        kind,
                        refs,
                    })
                })
                .collect();
            let lair = (r.i("room_type") == ROOM_LAIR).then(|| {
                let code = format!(
                    "{}-{}-{}",
                    r.i("mongroup"),
                    r.i("minlevel"),
                    r.i("maxlevel")
                );
                Lair {
                    max: r.i("maxmonsters"),
                    monsters: self.lair_monsters(
                        r.i("genmonster"),
                        r.i("mongroup"),
                        r.i("minlevel"),
                        r.i("maxlevel"),
                    ),
                    group: code.clone(),
                    code,
                    scripted: false,
                }
            });
            rooms.push(Room {
                map,
                room: r.i("room"),
                name: r.s("name").to_string(),
                light: r.i("light"),
                shop: r.i("shopnum"),
                npc: r.i("specmon"),
                cmd: r.i("cmdtext"),
                spell: r.i("roomspell"),
                delay: r.i("regendelay"),
                placed: placed
                    .get(&id)
                    .into_iter()
                    .flatten()
                    .map(|&p| self.room_placed.row(p).i("item"))
                    .filter(|&n| n != 0)
                    .collect(),
                lair,
                exits,
                db: Some(i),
            });
        }
        self.rooms = rooms;
        self.index_rooms();
    }

    /// Marks the rooms a pack's script fills as the lairs they are. One that's a lair by its
    /// record too makes its own monsters as well.
    fn scripted_lairs(&mut self) {
        for r in self.web_lairs.iter() {
            let Some(&i) = self.room_ix.get(&(r.i("map"), r.i("room"))) else {
                continue;
            };
            let l = self.rooms[i].lair.get_or_insert_with(|| Lair {
                max: 0,
                monsters: Vec::new(),
                group: String::new(),
                code: String::new(),
                scripted: true,
            });
            l.max = l.max.max(r.i("most"));
            for n in r.s("monsters").split(',').filter_map(|n| n.parse().ok()) {
                if !l.monsters.contains(&n) {
                    l.monsters.push(n);
                }
            }
            // the set writes one too, with a group that says nothing about it
            if self.rooms[i]
                .db
                .is_none_or(|d| self.db_rooms.row(d).i("room_type") != ROOM_LAIR)
            {
                let l = self.rooms[i].lair.as_mut().expect("just made");
                (l.scripted, l.group, l.code) = (true, String::new(), String::new());
            }
        }
    }

    /// The monsters a lair makes, by the rule of `smt monster location`: its own generation
    /// monster if it names one; otherwise those of its group (any, for -1) whose generation
    /// index is inside its level range, and none when the upper limit is 0.
    pub fn lair_monsters(&self, genmon: i64, group: i64, min: i64, max: i64) -> Vec<i64> {
        if genmon != 0 {
            return vec![genmon];
        }
        if max == 0 {
            return Vec::new();
        }
        self.monsters
            .iter()
            .filter(|m| {
                (group == -1 || m.i("montype") == group)
                    && min <= m.i("genindex")
                    && m.i("genindex") <= max
            })
            .map(|m| m.i("number"))
            .collect()
    }

    fn index_rooms(&mut self) {
        self.room_ix = self
            .rooms
            .iter()
            .enumerate()
            .map(|(i, r)| ((r.map, r.room), i))
            .collect();
        self.maps = BTreeMap::new();
        for (i, r) in self.rooms.iter().enumerate() {
            self.maps.entry(r.map).or_default().push(i);
        }
    }

    fn cross_reference(&mut self) {
        let mut x = Xref::default();
        for (i, r) in self.shop_items.iter().enumerate() {
            if r.i("item") != 0 {
                x.item_shops.entry(r.i("item")).or_default().push(i);
            }
        }
        for r in self.monster_items.iter() {
            if r.i("item") != 0 {
                x.item_drops
                    .entry(r.i("item"))
                    .or_default()
                    .push((r.i("monster"), Carry::Slot(r.i("pct"))));
            }
        }
        for m in self.monsters.iter() {
            for (col, how) in [("weapon", Carry::Weapon), ("wornitem", Carry::Worn)] {
                if m.i(col) != 0 {
                    x.item_drops
                        .entry(m.i(col))
                        .or_default()
                        .push((m.i("number"), how));
                }
            }
        }
        for (i, r) in self.room_floor.iter().enumerate() {
            if r.i("item") != 0 && self.room_id.contains_key(&r.i("room_id")) {
                x.item_floor.entry(r.i("item")).or_default().push(i);
            }
        }
        for room in &self.rooms {
            let key = (room.map, room.room);
            for &n in &room.placed {
                x.item_placed.entry(n).or_default().push(key);
            }
            if room.shop != 0 {
                x.shop_rooms.entry(room.shop).or_default().push(key);
            }
            if room.npc != 0 {
                x.monster_npc.entry(room.npc).or_default().push(key);
            }
            if let Some(l) = &room.lair {
                for &m in &l.monsters {
                    x.monster_lairs.entry(m).or_default().push(key);
                }
            }
            for e in &room.exits {
                if let Some(t) = e.target {
                    x.linked_from.entry(t).or_default().push((key, e.dir));
                }
                for r in &e.refs {
                    match *r {
                        Ref::Item(n) => x.item_exits.entry(n).or_default().push((key, e.dir)),
                        Ref::Spell(n) => x.spell_exits.entry(n).or_default().push((key, e.dir)),
                        _ => {}
                    }
                }
            }
        }
        for (i, a) in self.active_monsters.iter().enumerate() {
            x.active_in
                .entry((a.i("map"), a.i("room")))
                .or_default()
                .push(i);
            x.active_of.entry(a.i("knownnum")).or_default().push(i);
        }
        x.scripts = self.scripts();
        x.spells_used = self.spells_used(&x);
        x.monsters_used = self.monsters_used(&x);
        self.xref = x;
    }

    /// The monsters the game can bring in (see [`Xref::monsters_used`]), only those that
    /// exist.
    fn monsters_used(&self, x: &Xref) -> std::collections::HashSet<i64> {
        let mut used: Vec<i64> = Vec::new();
        used.extend(x.monster_lairs.keys());
        used.extend(x.monster_npc.keys());
        // a room's spawns, as the engine's generate_monster picks them: Normal, Shop, Arena
        // and Lair rooms that hold monsters; its specific monster, else the pool of its
        // group and level range (none when the range's top is 0); and its own monster
        for room in &self.rooms {
            let Some(d) = room.db.map(|d| self.db_rooms.row(d)) else {
                continue;
            };
            used.push(d.i("specmon"));
            if (0..=ROOM_LAIR).contains(&d.i("room_type")) && d.i("maxmonsters") > 0 {
                used.extend(self.lair_monsters(
                    d.i("genmonster"),
                    d.i("mongroup"),
                    d.i("minlevel"),
                    d.i("maxlevel"),
                ));
            }
        }
        for t in [
            &self.item_abilities,
            &self.monster_abilities,
            &self.spell_abilities,
        ] {
            used.extend(
                t.iter()
                    .filter(|a| a.i("ability") == ABILITY_SUMMON)
                    .map(|a| a.i("value")),
            );
        }
        used.extend(
            x.scripts
                .keys()
                .filter(|(t, _)| *t == Thing::Monster)
                .map(|&(_, n)| n),
        );
        used.into_iter()
            .filter(|n| self.monster_ix.contains_key(n))
            .collect()
    }

    /// The spells something uses (see [`Xref::spells_used`]), only those that exist.
    fn spells_used(&self, x: &Xref) -> std::collections::HashSet<i64> {
        use super::views::SPELL_ABILITIES;
        use silvermere_types::names::ABILITY_NAMES;
        let mut used: Vec<i64> = Vec::new();
        // learned: its school, at a magic level some class reaches, level 1 and up
        for s in self
            .spells
            .iter()
            .filter(|s| s.i("level") > 0 && s.i("magery") != 0)
        {
            if self
                .classes
                .iter()
                .any(|c| c.i("magery") == s.i("magery") && c.i("magelvl") >= s.i("magelvl"))
            {
                used.push(s.i("number"));
            }
        }
        used.extend(self.monster_spells.iter().map(|c| c.i("spell")));
        used.extend(self.web_casts.iter().map(|c| c.i("spell")));
        for a in self.monster_attacks.iter() {
            match a.i("kind") {
                2 => used.push(a.i("accuracy")),
                1 => used.push(a.i("hitspell")),
                _ => {}
            }
        }
        for m in self.monsters.iter() {
            used.extend([m.i("deathspell"), m.i("createspell")]);
        }
        for t in [&self.item_abilities, &self.spell_abilities] {
            used.extend(
                t.iter()
                    .filter(|a| {
                        let name = crate::lookup::named(ABILITY_NAMES, a.i("ability"));
                        SPELL_ABILITIES.contains(&name.as_str())
                    })
                    .map(|a| a.i("value")),
            );
        }
        used.extend(self.item_negates.iter().map(|x| x.i("spell")));
        used.extend(self.rooms.iter().map(|r| r.spell));
        used.extend(self.db_rooms.iter().map(|r| r.i("picktrap")));
        used.extend(x.spell_exits.keys());
        used.extend(
            x.scripts
                .keys()
                .filter(|(t, _)| *t == Thing::Spell)
                .map(|&(_, n)| n),
        );
        used.into_iter()
            .filter(|n| self.spell_ix.contains_key(n))
            .collect()
    }

    /// (spell or monster) → the scripts that cast, teach or summon it. A command line
    /// counts what its own clauses do and everything the blocks it goes on in do, however
    /// deep (each block worked out once). A block an ability triggers is all clauses.
    fn scripts(&self) -> HashMap<(Thing, i64), Vec<(Owner, String)>> {
        let mut memo: HashMap<i64, Vec<Effect>> = HashMap::new();
        let mut commands: Vec<(Owner, i64)> = self
            .rooms
            .iter()
            .filter(|r| r.cmd != 0)
            .map(|r| (Owner::Room((r.map, r.room)), r.cmd))
            .collect();
        commands.extend(
            self.items
                .iter()
                .filter(|r| r.i("textnum") != 0)
                .map(|r| (Owner::Item(r.i("number")), r.i("textnum"))),
        );
        commands.extend(
            self.monsters
                .iter()
                .filter(|r| r.i("talktext") != 0)
                .map(|r| (Owner::Monster(r.i("number")), r.i("talktext"))),
        );
        let mut out: HashMap<(Thing, i64), Vec<(Owner, String)>> = HashMap::new();
        let mut add = |owner: Owner, how: String, (thing, n, _): Effect| {
            let v = out.entry((thing, n)).or_default();
            if !v.iter().any(|(o, h)| *o == owner && *h == how) {
                v.push((owner, how));
            }
        };
        for (owner, block) in commands {
            for line in self.text(block).unwrap_or("").split(['\r', '\n']) {
                let Some((phrase, clauses)) = script_line(line) else {
                    continue;
                };
                let mut effects: Vec<Effect> = Vec::new();
                for (verb, args) in &clauses {
                    effects.extend(script_effect(verb, args));
                    if let Some(b) = script_jump(verb, args) {
                        effects.extend(self.block_effects(b, &mut memo, &mut Vec::new()));
                    }
                }
                effects.sort_unstable();
                effects.dedup();
                for e in effects {
                    add(owner, format!("\"{phrase}\" {}", e.2), e);
                }
            }
        }
        // the blocks abilities trigger
        let triggered = [
            (&self.item_abilities, "item"),
            (&self.monster_abilities, "monster"),
            (&self.spell_abilities, "spell"),
        ];
        for (table, col) in triggered {
            for a in table
                .iter()
                .filter(|a| a.i("ability") == ABILITY_TEXT_BLOCK)
            {
                let owner = match col {
                    "item" => Owner::Item(a.i(col)),
                    "monster" => Owner::Monster(a.i(col)),
                    _ => Owner::Spell(a.i(col)),
                };
                for e in self.block_effects(a.i("value"), &mut memo, &mut Vec::new()) {
                    add(owner, format!("its text block {} {}", a.i("value"), e.2), e);
                }
            }
        }
        out
    }

    /// Every effect of block `b`, its jumps followed (`path`: the blocks being worked out,
    /// so a loop ends).
    fn block_effects(
        &self,
        b: i64,
        memo: &mut HashMap<i64, Vec<Effect>>,
        path: &mut Vec<i64>,
    ) -> Vec<Effect> {
        if let Some(v) = memo.get(&b) {
            return v.clone();
        }
        if path.contains(&b) {
            return Vec::new();
        }
        path.push(b);
        let mut effects = Vec::new();
        // a block gone on in is all clauses, its lines' first parts too (a random table's
        // roll is no clause and does nothing)
        for line in self.text(b).unwrap_or("").split(['\r', '\n']) {
            for (verb, args) in line.split(':').map(clause) {
                effects.extend(script_effect(&verb, &args));
                if let Some(next) = script_jump(&verb, &args) {
                    effects.extend(self.block_effects(next, memo, path));
                }
            }
        }
        path.pop();
        effects.sort_unstable();
        effects.dedup();
        memo.insert(b, effects.clone());
        effects
    }

    /// The text of message `n`'s three parts, or `None`.
    pub fn message(&self, n: i64) -> Option<[&str; 3]> {
        let r = self.messages.row(*self.message_ix.get(&n)?);
        Some([r.s("text0"), r.s("text1"), r.s("text2")])
    }

    /// The help topic for `name` (a class or race): the first, in file order, whose topic
    /// words hold the name or its plural as whole words ("Gaunt One" in "Gaunts Gaunt
    /// Ones"), case ignored.
    pub fn help_for(&self, name: &str) -> Option<&str> {
        let name = name
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase();
        if name.is_empty() {
            return None;
        }
        let (one, many) = (format!(" {name} "), format!(" {name}s "));
        self.help
            .iter()
            .find(|(words, _)| {
                let words = format!(
                    " {} ",
                    words
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ")
                        .to_lowercase()
                );
                words.contains(&one) || words.contains(&many)
            })
            .map(|(_, text)| text.as_str())
    }

    /// The text block `n`.
    pub fn text(&self, n: i64) -> Option<&str> {
        self.texts.get(&n).map(String::as_str)
    }

    /// The name of a record of `table` (by its index), or `None`.
    pub fn name_in(&self, table: &Table, ix: &HashMap<i64, usize>, n: i64) -> Option<String> {
        ix.get(&n).map(|&i| table.row(i).s("name").to_string())
    }
}

/// The help file's topics: words and text, with the server's default talk and yell
/// characters filled in.
fn load_help(dir: &Path) -> std::result::Result<Vec<(String, String)>, String> {
    use silvermere_text::catalogue::HELP_END_MARK;
    use silvermere_text::package::{help_topics, parse_msg};
    const FILE: &str = "WCCMMHLP.MSG";
    let path = dir.join(FILE);
    let data = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let entries = parse_msg(FILE, &data).map_err(|e| e.to_string())?;
    let topics = help_topics(&entries).map_err(|e| e.to_string())?;
    Ok(topics
        .topics
        .into_iter()
        .filter(|t| t.words != HELP_END_MARK)
        .map(|t| {
            let text = t
                .text
                .replace("{talk_char}", ".")
                .replace("{yell_char}", "\"")
                .replace("{{", "{")
                .replace("}}", "}");
            (t.words, text)
        })
        .collect())
}
