# silvermere-tools

`smt` (silvermere manipulation tools): one command line for looking at and changing a [silvermere](https://github.com/jyurkiw/silvermere-lua) world's database, on SQLite or PostgreSQL.

> **Stop the server before changing anything.** silvermere keeps the world in memory and writes it back as it runs, so a change made while the server is up would be overwritten. smt refuses to make one: it takes the server's own lock on the database first. Looking is safe at any time.

## Install

```sh
cargo install --git https://github.com/jyurkiw/silvermere-tools
```

## Configuration

smt reads a TOML file that says which database to use and how to reach it. It looks for, in order:

1. `--config <file>`
2. `$SMT_CONFIG`
3. `smt.toml` in the current directory
4. `smt/smt.toml` in your configuration directory (`~/.config` on Linux, `%APPDATA%` on Windows, `~/Library/Application Support` on macOS)

To start, copy [`smt.example.toml`](smt.example.toml) to one of those places and edit it.

```toml
database = "sqlite"            # or "postgres"

[sqlite]
path = "/srv/silvermere/data/silvermere.db"

[postgres]
host = "localhost"             # the default
port = 5432                    # the default
database = "silvermere"        # the default
user = "silvermere"
password = "secret"
```

With only one of `[sqlite]` and `[postgres]`, `database` can be left out.

`smt serve` reads an optional `[web]` table:

```toml
[web]
listen = "127.0.0.1:8470"      # the default; "0.0.0.0:8470" opens it to other machines
mudplay_set = 'C:\Users\me\AppData\Local\MudPlay\game data\silvermere'
reload = 300                   # rebuild the website database every 5 minutes
assets = 'E:\repos\silvermere-lua\data\assets'   # the server's assets: WCCMMHLP.MSG, the help
scripts = 'E:\repos\silvermere-lua\scripts'   # the server's scripts folder: its packs are shown too
database = 'E:\silvermere\site.db'   # SQLite: the website database's file (default: <name>.web.db beside the live one)
schema = "web"                 # PostgreSQL: the website database's schema in the live database
```

| Option | |
|---|---|
| `--db <address>` | The whole database address, over the file's: see below. Not with `--sl` or `--pg`. |
| `--sl` | Use the `[sqlite]` database, whatever `database` says. |
| `--pg` | Use the `[postgres]` database. Not with `--sl`. |
| `-u`, `--user` | The PostgreSQL user, over the file's. |
| `-p`, `--password` | The PostgreSQL password, over the file's. |

`--db` works with every command, `smt serve` included, and takes the place of `database`, `[sqlite]` and `[postgres]`:

```sh
smt serve --db postgres://localhost:5433/silvermere
smt serve --db "sqlite:C:/silvermere/data/silvermere.db"
```

A PostgreSQL address is `postgres://user:password@host:port/database`. Without a port it's 5432, whatever the file says, and without a database `silvermere`. Without a user it signs in with the file's `user` and `password`, or `-u` and `-p`: best left that way, as a password on the command line can be read in the shell's history. Special characters in a password are written as `%` codes (`@` is `%40`). With `--db` smt can do without a configuration file.

smt never creates a database: a wrong SQLite path is an error.

## Commands

| Command | |
|---|---|
| `smt characters` | Every character's ID and full name. |
| `smt characters full` | ID, name, class, level, map, room, wealth, experience, experience to the next level and alignment. |
| `smt characters locations` | ID, name, map, room and the room's name. |
| `smt character <who>` | One character, as `smt characters`. Add `full` or `locations` for those views. |
| `smt character <who> add <coin> <number>` | Give coins: `copper`, `silver`, `gold`, `platinum` or `runic`. A character holds at most 4,294,967,295 of each. |
| `smt character <who> add xp <number>` | Give experience, as the game adds it (with no training cap). |
| `smt character <who> set location <map/room>` | Move the character, e.g. `1/14`. The map and room must exist. |

| `smt mon(ster) search <pattern>` | Monsters whose name matches: ID, name, XP for a kill (exp × level), HP and AC. |
| `smt mon(ster) disp(lay) <name or ID>` | One monster's record: type, XP, HP, AC/DR, alignment, attacks, what it carries and casts, its description. |
| `smt mon(ster) loc(ation) <name or ID>` | The lairs (map, room, name) that can make the monster. |

| `smt item search <pattern>` | Items whose name matches: ID, name, the shops that sell it (with their map/room), the price there, the price a shop pays, the copies allowed (0: no limit) and the copies in play. |
| `smt item categories` | The item categories (item types) and how many items each has. |
| `smt item(s) list <category> [pattern]` | The items of a category, by number or name (e.g. `weapon`, `sc`, `9`), or those of it whose name matches. |

| `smt item grant <item> <character> [number]` | Put copies of an item (by number or name, 1 by default) into a character's inventory. A key goes on the key ring. |
| `smt item remove <item> <character> [number]` | Take up to that many copies out of the inventory, then the key ring. |

| `smt map list` | Each map's number, room count and most common room name. The world records no map names. |
| `smt map <map> list` | The map's room names, and how many rooms have each. |
| `smt map <map> search <pattern>` | The map's rooms whose name matches: room number, name, the room's own monster (its NPC) and whether it's a lair. |

| `smt mudplay-set --base <set> --out <set> --scripts <dir>` | Build a [MudPlay](#mudplay-sets) game-data set of the world with the script packs' monsters and rooms in it. `--verify` also checks the mapping against the base set. |

| `smt serve` | Serve the world as a web page. See [The web page](#the-web-page). |

Grant and remove change the character the way the game's own giving and taking do:

- A new copy has the item's charges. The weight carried goes up or down with it.
- A limited item's copies are recorded against the character and counted in play. A grant needs a copy free.
- When the last carried copy of a wielded or worn item goes, it comes off with its abilities (the hit points it gave and the spells it taught). A readied light takes its light with it.
- A grant that can't be done in full (not enough free slots or limited copies) changes nothing.
- smt doesn't refuse a load the character can't carry: that's the sysop's call.

Prices are for a character of Charm 50, the middle. At 50 a shop sells at its markup exactly and pays half the item's cost. Each shop room selling an item gets its own line, since shops have different markups.

A search pattern of plain text matches anywhere in the name, case ignored. With `*` (any run of letters) or `?` (one letter), it must match the whole name: `*rat` finds "giant rat" but not "giant rattlesnake".

A monster (or item) named by name is the one with that name, or else the first by number whose name starts with it.

A monster's lairs are the Lair rooms that make it. That's a lair that names it as its own monster, or one with no monster of its own whose group is the monster's (or any group) and whose level range holds the monster's generation index.

`<who>` is a character ID or a first name, case ignored. Part of a name will do: the first character, by ID, whose first name starts with it. A whole name always wins over a partial one.

Wealth is the coins carried, summed up in the top coin the total reaches: `12.34p` is 12 platinum and 34 gold. Silver shows one decimal and copper none, and lower places are cut off, not rounded. Experience to the next level uses the race's and class's experience percentages, as the character sheet does.

`smt help <command>` (or `--help` on any command) shows its options.

### MudPlay sets

MudPlay reads the game from a set: a folder of JSON tables in the columns of Nightmare Redux's MDB export, under `%LOCALAPPDATA%\MudPlay\game data`. The server's script packs add monsters and rooms to the world when it starts, without writing them to the database, so a set imported from the stock MDB doesn't have them: MudPlay can't name a pack's monster (and so never attacks it) or place you on a pack's map.

`smt mudplay-set` builds a set that has them:

```sh
smt mudplay-set --scripts /srv/silvermere/scripts \
  --base "%LOCALAPPDATA%\MudPlay\game data\data-v1.11p" \
  --out "%LOCALAPPDATA%\MudPlay\game data\silvermere"
```

- `--scripts` is the server's scripts folder, the one with `packs` and `ids.lock`. The packs run there as the server runs them at start, so a pack's monster gets the number the server gives it. smt never writes `ids.lock`: if the packs name a record it has no number for, smt warns you to start the server once and build again.
- `--base` is a set imported from the stock MDB. Its tables are copied as they are, so the columns NMR works out itself (average damage, lair figures, where a monster is summoned) stay right for the stock world.
- `--out` is the new set's folder, and its name is the set's name in MudPlay. Pick it from the Game Data menu. Building again into the same folder replaces its tables and keeps MudPlay's own files there (loops, favourites, edits). It can't be the base.

A monster or room a pack adds gets a row of its own. One a pack changes (a stock room given a new exit) keeps its base row, with only the columns the change touches rewritten. Monsters and rooms are the tables done so far: a pack's items, spells, classes and shops aren't in the set yet.

`--verify` writes every stock monster and room as smt would and counts the columns that differ from the base set, with an example of each: a check that smt writes the columns as NMR does. Some differences are expected. NMR works out an attack's true chance from its energy, keeps stale percentages in empty drop slots, and writes a lever's action in place of the exit it opens. smt only rewrites those columns for records a pack changes.

### The web page

`smt serve` serves the world as a web page at http://127.0.0.1:8470/: a tab for each kind of thing, a list beside the entry picked from it, and every item, monster and room an entry names is a link. It only shows the world, unless `--edit` is given. Items show where to get them (shops and prices, monsters that carry them, rooms they're placed or lying in, exits they open); monsters show their attacks with the attack's message text, what they carry, the lairs that make them and how many are alive; rooms show their exits in words, what's in them now and the rooms that lead to them. Classes show their hit points, weapons, armour and magic, level titles, the spells they can cast, their trainers and the items limited to them; races their stat ranges, abilities and the items limited to them. Spells list the ones players learn (level 1 and up) by school, level and name or command; every spell, the monsters' and items' own too, has a page with its effect, strength by caster level, the classes that learn it and everything that casts, teaches, negates or traps with it: monsters, items, other spells, rooms and exits, and the commands of room, item and monster scripts, followed through the blocks they go on in. Every page ends with the record as stored.

```sh
smt serve --mudplay-set "%LOCALAPPDATA%\MudPlay\game data\silvermere"
```

| Option | |
|---|---|
| `--listen <addr:port>` | Where to listen, over `[web] listen`. The default, `127.0.0.1:8470`, is this machine only. On any other address anyone who can reach it can read the whole world, characters included: there's no sign-in. |
| `--mudplay-set <dir>` | The Rooms tab's MudPlay set, over `[web] mudplay_set`. |
| `--reload <secs>` | Rebuild the website database this often, over `[web] reload`. |
| `--scripts <dir>` | The server's scripts folder, the one with `packs` and `ids.lock`, over `[web] scripts`. Its packs are run into the website database. Without it the page shows the world without them. |
| `--assets <dir>` | The server's assets folder, over `[web] assets`. Its `WCCMMHLP.MSG` gives each class and race page the game's help screen. Without it, those pages have no help. |
| `--in-container` | smt runs in a container: see [In a container](#in-a-container). |
| `--edit` | Let the page change characters, the packs' `pack.toml` and smt's settings: see [Editing characters](#editing-characters), [Packs](#packs) and [Settings](#settings). Only on an address that's this machine's alone, or with `--in-container`. |

#### In a container

In a container, `127.0.0.1` is the container's own, so a page listening there can't be reached from outside it. `--in-container` listens on `0.0.0.0:8470` instead (unless `--listen` or `[web] listen` says otherwise), and allows `--edit`. Publish the port to your own machine alone, with the `127.0.0.1:` in front:

```sh
docker run -d --network <the database's network> -p 127.0.0.1:8470:8470 <image> smt serve --in-container --edit
```

Then open http://127.0.0.1:8470/. The page answers only to `localhost` and `127.0.0.1`, and refuses any other name. But it has no sign-in, and that check isn't one: published without the `127.0.0.1:`, or to other containers on its networks, the page can be read, and with `--edit` changed, by anyone who sets out to. In `smt.toml`, the PostgreSQL `host` is the database container's name and the `port` its own (5432), not the one published to your machine.

#### Editing characters

With `smt serve --edit`, a character's page has forms to:
- set the **coins** they carry;
- set the balance of each **bank book** they have. Loans aren't changed, and a new book is opened by a first deposit in the game;
- set the **level**, 1 to 255. The page says what the level chosen needs and changes before it asks:
  - **Going up** gives what training would: the character points, the lives (up to 9), and the experience the level needs, if they have less. It costs nothing and asks for no trainer or quest. Spells aren't learned, and a Kai class gets its new powers the next time it uses TRAIN at a trainer.
  - **Going down** leaves exactly the experience the level needs. At the next login the game resets the stats and gives the points back to spend again, ends the spells in effect, and moves the character to the reincarnation room.
  - Either way the game rolls the random hit points again for every level at the next login, and works out the title, hit points and skills then. Until that login the sheet shows the old ones;
- **give an item**, by name or number, as `smt item grant` does. Keys go on the key ring, a full pack is refused, and limited items keep to their limit. Packs' items can be given too, once the server has started with the pack and has a number for them in `ids.lock`.

**You can't make edits to a server that is running.** Stop it first. A change takes the server's own lock on the database, and is refused while the server has it. So check the database named in the warning on the page: with `smt.toml` pointing at another one than the server's, the change goes there. There's no undo.

#### Packs

The **Packs** tab lists the script packs installed in the server's scripts folder (`--scripts`), with each one's version and description, its `README.md` and its `pack.toml`. It reads the folder as it is now, so a pack that keeps the others from running is listed too, with what's wrong with it.

HTML written in a README is shown as text, its links work only if they go to a web or mail address, and its pictures aren't fetched.

With `--edit`, `pack.toml` can be changed:

- The game server reads it when it next starts, so it doesn't have to be stopped. The website database is built again right away.
- Nothing is saved if the server couldn't read the result as that pack's `pack.toml`, or if the file has changed since the page read it. What would still stop the server, such as a needed pack that isn't installed, is saved with a warning.
- The pack then counts as edited since it was installed: `silvermere scripts update` warns before it puts the published file back.
- smt must be able to write to the folder. In a container, that means a scripts volume that isn't mounted read-only (`:ro`).

#### Settings

With `--edit` the page also has a **Settings** tab for smt's own configuration file, the one this run was started with. It has everything smt reads from it, says what each setting does and its default, and marks the ones this run was given on the command line. It never touches the game server's own configuration, and the server doesn't have to be stopped.

- A change takes effect the next time `smt serve` is started.
- Emptying a field takes its setting out of the file. The rest of the file stays as it is, comments and order included; only a comment on the same line as the setting goes with it.
- The PostgreSQL password is never shown: the page says whether there is one, and can replace or remove it.
- Nothing is saved if smt couldn't read the result, or if the file has changed since the page read it.

#### The website database

The page itself never reads the live database, apart from the character forms. `smt serve` builds a **website database** when it starts, and builds it again from scratch on the page's **Reload** button: what the server or the packs changed since shows up then. A build:

1. Copies silvermere's tables from the live database, all from one moment, so it's safe while the server runs. Account passwords, emails and suicide passwords are left out, and so are the sanctions, IP bans and event log.
2. On PostgreSQL, copies each pack's own tables too, columns, keys and rows, into `web__<the pack's schema>`.
3. Runs the packs over the copy, as the server does at start, and writes what they add and change. Which pack made or changed each record, and the record before and after, are kept in `web_origins` and `web_before`; the packs are in `web_packs` and the build in `web_build`.
4. Puts the finished copy in place of the last one. If a build fails, the last one stays.

On SQLite the website database is a file beside the live one. On PostgreSQL it's the schema `web` in the live database, so smt's user must be allowed to create schemas there (`GRANT CREATE ON DATABASE`). smt replaces the schemas `web`, `web_next` and those starting `web__` or `web_next__` on every build: keep nothing of your own in them.

If the packs can't run, the page shows the world without them, with **Packs didn't run** at the top; rest the pointer on it for the reason.

Fields that play changes (stock, copies in play, monsters alive, what's on the floor) are marked *live*, as of the last read.

The Rooms tab reads the rooms from a MudPlay set built with `smt mudplay-set`, which has the world as the server runs it and already puts exits and lairs into words. A room the website database doesn't have, and an exit to one, is hidden: give `--scripts` to have the packs' rooms. Room descriptions and what's in a room now still come from the database. With no set, or one that can't be read, the rooms come from the database.

A lair that a pack's script fills (the commons pack's `den` and `arena-spawn` lairs, or any room given to `sm.define.lair`) is shown as a lair here, on the map, on its monsters' pages and in the MudPlay set. Its page says **Filled by: a pack's script** and lists every monster the script may pick. `smt monster location` and `smt map search` read the live database, so they don't know these.

Spells that a pack's script casts for a monster (`sm.define.cast`), such as a boss's, are on the monster's page in **Casts**, under **Cast by a pack's script**, with when it casts them. The spell's page names the monster too. The MudPlay set doesn't have them.

The game has no names for maps, so a map is listed by its most common room name, unless a pack names it with `sm.define.map`.

The Map tab draws the rooms on a grid, north up, one floor at a time, laid out and coloured as MudPlay's map does it (lairs, shops, room spells, stairs; trapped, hidden, one-way and spell-casting exits). Drag to move and use the wheel to zoom. Click a room to pick it: the panel beside the map lists its exits, which pick their rooms on the map (up and down open the other floor), and **Open in Rooms tab** opens its page. The map stays where it was left, and the Map tab goes back to it. A room's page has a **Show on map** button that opens the map with that room picked and in the middle. Right-click a room for the exits that leave what's drawn (up, down, onto another map, or to a room the layout couldn't place) and go there; ctrl-click does the same at once when there's only one. Rest the pointer on a room for a card beside the sidebar with its map and room number, name, hidden exits, doors and locks, traps, the other exits that ask something of you, and the monsters it makes (links to their pages). The card gives each exit's numbers with the server's rules: a pick or bash succeeds on d100 under Picklocks or Strength plus the door's bonus; a hidden exit is found on d100 under Perception − 15; a trap is found on d100 under Traps (a spell trap never) and disarmed on d100 under Disarm. Traps have no difficulty of their own. The room's page shows the same under its exits. Each area is always laid out from the same room, so its picture doesn't change with the room asked for. Where the world doesn't lie flat, an exit is drawn dashed between rooms that can't sit side by side, or as a short stub to a room that couldn't be placed.

The Shops tab lists the shops by zone (the map their rooms are on), type and name; gang shops are left out for now. A shop's page links its rooms, each with a button to the map, and lists:
- **Sells:** each item on its shelves, with price (cost plus markup, at Charm 50), live stock against the ceiling, and how the slot restocks.
- **Buys:** each item the shop will take and what it pays. A shop buys only what one of its slots lists. A slot with a ceiling of 0 never holds stock, so the shop buys that item and never sells it; those are marked "buys only".

On the map, a shop room's sidebar, hover card and right-click menu link to its shop.

The Characters tab lists every character (name, race, class, level, experience, room, last on, gang), filtered by name, class and race. A character's page has the sheet (stats base and now, hit points, mana or kai, energy, magic resistance, weight, skills), progress (experience and what's left to the next level, lives, character points, time played, last on and last death), money (coins carried, bank books), equipment (wielded weapon, worn items by slot, inventory with uses, key ring), magic (spellbook, spells in effect with rounds left, abilities), social (gang, title, hair, eyes, alignment from the evil points, the MajorMUD Plus description and registry) and place (the room, with a button to the map, and the recent rooms). Items, spells, class, race, rooms and the gang are links, and colour codes in titles and descriptions are drawn as colours. The suicide password, the account's password hash and its email are never read into the page. The total armour class and damage resistance aren't shown, only the bonuses the character has been given.

A class's page has an experience table: pick a race (each is listed with its experience percentage) and it shows, for levels 1 to 50, the total experience needed to be that level and the part earned since the level before, at the class's and race's percentages added.

The Gangs tab lists the gangs by name or leader: name, leader, members, experience, date founded (UTC) and flags in words (disbanded, deleted at cleanup, hidden from the top gangs list, experience has overflowed). A gang's page lists its members (the characters whose gang it is, with level, class and race, each linked to the Characters tab), its flags, and its gang house. A gang has no house column: as the server does at its daily cleanup, a gang holds the house whose number is on a Gang House Deed carried by one of its members, and the page links the room or rooms set up as that house. Gang-house description files (`WCC*.HSE`) aren't shown yet.

The Help tab lists the game's help topics (the `help_topics` table) and, as a section of their own, its social actions. A search matches topic words first, then the text (the list says which, and shows the matching line for a text match). A topic's page shows its text as the game shows it, its colour codes drawn as coloured spans. A social action's page shows what it targets and each of its texts, by who sees it. The jump box finds topics and actions too. The help here is the database's; the `--assets` file only feeds the class and race pages.

Press `/` to jump to anything by name or number, or to a room as `map/room`.

## Development

`cargo test` runs against a fresh SQLite database. To run the tests against PostgreSQL, as CI also does, set `SILVERMERE_DATABASE_URL` to a server where the user may create databases:

```sh
SILVERMERE_DATABASE_URL=postgres://silvermere:silvermere@localhost:5432/silvermere cargo test
```

### Browser tests

`e2e/` holds Playwright tests of `smt serve`: every tab, the map's canvas, hover card and menus, run headless in a browser of their own. They need Node and a Rust toolchain:

```sh
npm ci
npx playwright test
```

Playwright writes a small test world (`tests/e2e_world.rs`, SQLite and a MudPlay set) into `e2e/.world` and serves it on port 8472. Locally the tests use the installed Chrome. To use Playwright's own Chromium, run `npx playwright install chromium` and set `PW_CHANNEL=chromium`. CI does this. More in `e2e/README.md`.
