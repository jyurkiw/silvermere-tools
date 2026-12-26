//! The command line.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};

/// smt (silvermere manipulation tools): look at and change a silvermere world's database.
///
/// Changes are written straight to the database. Stop the silvermere server first: it keeps
/// the world in memory and writes it back, so anything changed while it runs is overwritten.
#[derive(Debug, Parser)]
#[command(name = "smt", version)]
pub struct Cli {
    /// The configuration file. Without it: $SMT_CONFIG, then smt.toml in the current
    /// directory, then smt/smt.toml in your configuration directory.
    #[arg(long, global = true, value_name = "FILE")]
    pub config: Option<PathBuf>,
    /// Use the PostgreSQL database of the configuration, whatever its `database` says.
    #[arg(long, global = true, conflicts_with = "sl")]
    pub pg: bool,
    /// Use the SQLite database of the configuration, whatever its `database` says.
    #[arg(long, global = true)]
    pub sl: bool,
    /// The whole address of the database, over the configuration's: `postgres://` with the
    /// host, port and database (and the user and password, or they're the configuration's or
    /// `-u` and `-p`), or `sqlite:` with the file.
    #[arg(long, global = true, value_name = "ADDRESS", conflicts_with_all = ["pg", "sl"])]
    pub db: Option<String>,
    /// The PostgreSQL user, over the configuration's.
    #[arg(short = 'u', long, global = true)]
    pub user: Option<String>,
    /// The PostgreSQL password, over the configuration's.
    #[arg(short = 'p', long, global = true)]
    pub password: Option<String>,
    #[command(subcommand)]
    pub command: Command,
}

impl Command {
    /// Whether it changes the game's database, which needs the server stopped.
    pub fn changes(&self) -> bool {
        match self {
            Command::Character(c) => matches!(
                c.action,
                Some(CharacterAction::Add { .. } | CharacterAction::Set { .. })
            ),
            Command::Item { action } => {
                matches!(action, ItemAction::Grant { .. } | ItemAction::Remove { .. })
            }
            _ => false,
        }
    }
}

/// The commands.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// List the characters: ID and full name, or more with `full` or `locations`.
    Characters(CharactersArgs),
    /// One character, by ID or first name (the first whose name starts with it will do).
    Character(CharacterArgs),
    /// The items of the world.
    #[command(visible_alias = "items")]
    Item {
        #[command(subcommand)]
        action: ItemAction,
    },
    /// The maps and their rooms: `smt map list`, `smt map <map> list`, `smt map <map> search
    /// <pattern>`.
    Map {
        /// The map number (not for `smt map list`).
        map: Option<String>,
        #[command(subcommand)]
        action: MapAction,
    },
    /// The monsters of the world.
    #[command(visible_alias = "mon")]
    Monster {
        #[command(subcommand)]
        action: MonsterAction,
    },
    /// Build a MudPlay game-data set of the world as the server runs it: a base set imported
    /// from the stock MDB, plus the monsters and rooms the script packs add or change.
    MudplaySet(MudplaySetArgs),
    /// Serve the world as a web page: items, monsters and rooms in tabs, every reference a
    /// link. Read-only.
    Serve(ServeArgs),
}

/// `smt serve`.
#[derive(Debug, Args)]
pub struct ServeArgs {
    /// The address and port to listen on, over the configuration's `[web] listen`.
    /// The default, 127.0.0.1:8470, is this machine only; 0.0.0.0:<port> opens it to others.
    #[arg(long, value_name = "ADDR:PORT")]
    pub listen: Option<std::net::SocketAddr>,
    /// smt runs in a container whose port is published to this machine alone (`docker run
    /// -p 127.0.0.1:8470:8470`): listen on 0.0.0.0:8470 unless told otherwise, answer only to
    /// this machine's names (localhost, 127.0.0.1), and allow --edit there.
    #[arg(long)]
    pub in_container: bool,
    /// The MudPlay set folder the Rooms tab reads (as `smt mudplay-set --out` writes it),
    /// over the configuration's `[web] mudplay_set`. Without one the rooms come from the
    /// database.
    #[arg(long, value_name = "DIR")]
    pub mudplay_set: Option<PathBuf>,
    /// The server's assets folder, holding `WCCMMHLP.MSG` (the help shown with each class),
    /// over the configuration's `[web] assets`.
    #[arg(long, value_name = "DIR")]
    pub assets: Option<PathBuf>,
    /// Rebuild the website database every this many seconds, over `[web] reload` (0: never).
    #[arg(long, value_name = "SECS")]
    pub reload: Option<u64>,
    /// The server's scripts folder (with `packs` and `ids.lock`), over `[web] scripts`: its
    /// packs are run into the website database.
    #[arg(long, value_name = "DIR")]
    pub scripts: Option<PathBuf>,
    /// Let the page change characters (their coins, bank balances and items) and smt's own
    /// configuration file. Only when it listens to this machine alone; a change to a
    /// character needs the silvermere server stopped.
    #[arg(long)]
    pub edit: bool,
}

/// `smt mudplay-set`.
#[derive(Debug, Args)]
pub struct MudplaySetArgs {
    /// The set to build over: a MudPlay set folder imported from the stock MDB, such as
    /// `%LOCALAPPDATA%\MudPlay\game data\data-v1.11p`.
    #[arg(long)]
    pub base: PathBuf,
    /// The set folder to write, beside the base (its folder name is the set's name in
    /// MudPlay). Its tables are replaced; MudPlay's own files there (loops, edits) are kept.
    #[arg(long)]
    pub out: PathBuf,
    /// The server's scripts folder: the one holding `packs` and `ids.lock`.
    #[arg(long)]
    pub scripts: PathBuf,
    /// Also report the stock records whose columns, as smt writes them, differ from the
    /// base set's: a check of the mapping.
    #[arg(long)]
    pub verify: bool,
}

/// `smt item ...`.
#[derive(Debug, Clone, Subcommand)]
pub enum ItemAction {
    /// Items whose name matches (as monster search): ID, name, the shops that sell it and
    /// where, the price there and the price a shop pays (for a buyer or seller of Charm 50),
    /// the copies allowed (0: no limit) and the copies in play.
    Search { pattern: String },
    /// The item categories (item types) and how many items each has.
    Categories,
    /// The items of a category (by number or name), or those of it whose name matches.
    List {
        category: String,
        pattern: Option<String>,
    },
    /// Put copies of an item (by number or name) into a character's inventory (a key on
    /// the key ring).
    Grant {
        item: String,
        character: String,
        #[arg(default_value_t = 1, value_parser = clap::value_parser!(u32).range(1..))]
        count: u32,
    },
    /// Take up to that many copies of an item out of a character's inventory and key ring.
    Remove {
        item: String,
        character: String,
        #[arg(default_value_t = 1, value_parser = clap::value_parser!(u32).range(1..))]
        count: u32,
    },
}

/// `smt map [map] ...`.
#[derive(Debug, Clone, Subcommand)]
pub enum MapAction {
    /// Without a map: each map's number, room count and most common room name (the world
    /// has no map names). With one: its room names and how many rooms have each.
    List,
    /// The map's rooms whose name matches (as monster search): room number, name, the
    /// room's own monster and whether it's a lair.
    Search { pattern: String },
}

/// `smt monster ...`.
#[derive(Debug, Clone, Subcommand)]
pub enum MonsterAction {
    /// Monsters whose name matches: plain text anywhere in the name, or a whole-name pattern
    /// with * and ?. Shows ID, name, experience for a kill, hit points and armour class.
    Search { pattern: String },
    /// One monster's record, by number or name.
    #[command(visible_alias = "disp")]
    Display { who: String },
    /// The lairs (map and room) that can make the monster.
    #[command(visible_alias = "loc")]
    Location { who: String },
}

/// `smt characters`.
#[derive(Debug, Args)]
pub struct CharactersArgs {
    #[command(subcommand)]
    pub view: Option<View>,
}

/// What to show of a character.
#[derive(Debug, Clone, Subcommand)]
pub enum View {
    /// ID, name, class, level, map, room, wealth, experience, experience to the next level
    /// and alignment.
    Full,
    /// ID, name, map, room and the room's name.
    Locations,
}

/// `smt character <who>`.
#[derive(Debug, Args)]
pub struct CharacterArgs {
    /// A character ID, or a first name or the start of one.
    pub who: String,
    #[command(subcommand)]
    pub action: Option<CharacterAction>,
}

/// What to do with one character.
#[derive(Debug, Clone, Subcommand)]
pub enum CharacterAction {
    /// As `smt characters full`, for this character.
    Full,
    /// As `smt characters locations`, for this character.
    Locations,
    /// Give the character coins or experience.
    Add {
        /// What to add.
        what: Gain,
        /// How much.
        amount: u64,
    },
    /// Change something about the character.
    Set {
        #[command(subcommand)]
        what: SetWhat,
    },
}

/// What `add` gives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Gain {
    Copper,
    Silver,
    Gold,
    Platinum,
    Runic,
    /// Experience.
    Xp,
}

/// What `set` changes.
#[derive(Debug, Clone, Subcommand)]
pub enum SetWhat {
    /// Move the character to a room, written map/room (e.g. 1/14). The room must exist.
    Location {
        /// map/room
        place: String,
    },
}
