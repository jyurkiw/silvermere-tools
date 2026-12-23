# smt web: a browser front end for the silvermere database

Status: design, not built. 2026-12-16.

## Goal

A browser page that shows what's in a silvermere world, more easily than `smt` on the command line. It's for the sysop and builders to look things up.

- It reads the database named in `smt.toml`, the same way `smt` does (same lookup order, `--sl`/`--pg`, `-u`/`-p`).
- There's a tab across the top for each **kind of thing in the game**, not for each table. A monster is one entry made from `monsters` and `monster_attacks`, `monster_items`, `monster_spells`, `monster_abilities` and `monster_state`, with message numbers, item numbers and spell numbers turned into words and links.
- It covers what the old MudCentral site (`E:/repos/mudcentral`) covered: items by slot or type, monsters, spells by magic school, shops, where things drop. It builds all of that from the live database instead of hand-written HTML.
- **Read-only in the first version.** See [Writing](#writing-later) for why.

Not goals (yet): playing the game, editing, a public site for players, **anything from the mods** (script packs). See [Mods](#mods-not-shown-yet).

## Where it lives: `smt serve`

There's a new subcommand in silvermere-tools:

```sh
smt serve                 # http://127.0.0.1:8470, opens nothing, logs the URL
smt serve --port 9000 --open
smt --pg serve            # every global option works as it does for other commands
smt serve --mudplay-set "%LOCALAPPDATA%\MudPlay\game data\silvermere"
```

The MudPlay set the Rooms tab reads (see [Rooms and maps](#rooms-and-maps-from-the-mudplay-set)) can also be given in `smt.toml`, so it doesn't have to be typed each time:

```toml
[web]
mudplay_set = 'C:\Users\me\AppData\Local\MudPlay\game data\silvermere'
```

Why here, and not in silvermere-lua's `silvermere-web`:

- smt already has everything it needs: config loading, the `Db` handle, the silvermere-db repositories, the silvermere-types name tables and silvermere-rules (prices, experience). It also has the derived facts that took work to get right: kill XP, lair matching, shop prices at Charm 50, wealth summaries.
- It works when the server is stopped, and against any world file, the same as smt.
- `silvermere-web` is the server's player-facing site, and it doesn't know about the database on purpose (its `lib.rs` says so). This page needs the database.

The stack is the same as the server's web crate: **axum** on the tokio runtime smt already uses, so there are no new heavy dependencies. The front end is static HTML, CSS and JS **embedded in the binary** (`include_str!`), so `cargo install` is still the whole install. There's no Node, bundler or build step.

## Architecture

```
browser ──HTTP──▶ smt serve (axum)
                    ├── GET /            → embedded index.html / app.js / style.css
                    ├── GET /api/...     → JSON views
                    └── World snapshot (in memory)
                          ├── entity views (built from silvermere-db repos)
                          └── cross-reference index
                                ▲
                          silvermere-db ──▶ SQLite / PostgreSQL
```

### 1. Views shared by the CLI and the web (the main refactor)

Today each smt command builds a `String` table (for example, `monsters::display` puts together rows of `(&str, String)`). The web page needs the same facts in a structured form. So each command module is split in two:

- **A view**: a `#[derive(Serialize)]` struct that holds the facts in readable form (`MonsterView { number, name, kind: "Undead", kill_xp, attacks: Vec<AttackView>, drops: Vec<DropView>, lairs: Vec<RoomRef>, … }`).
- **A renderer**: the existing comfy-table output, now built from the view.

The CLI's output doesn't change, and its tests still pass. The web serves the same view as JSON, so the CLI and the web page can never disagree about a monster's XP or an item's price. New views for the web (spells, classes, races, shops, rooms) give smt new `display` commands almost for free.

### 2. The world snapshot

At start, `smt serve` loads all the content tables into memory through the silvermere-db repositories (`items.all()`, `monsters.all()`, `rooms.all()`…). A world is thousands of rows, so that's a few MB. Then it builds:

- **the views**, by number (rooms by `(map, room)`);
- **a cross-reference index**, the "where does this come from / what uses this" data that MudCentral wrote by hand:

| From | To | Built from |
|---|---|---|
| item | shops that sell it (with price, stock) | `shop_items`, `shop_stock`, the room with that `shopnum` |
| item | monsters that drop it (with %) | `monster_items`, `monsters.weapon`, `monsters.wornitem` |
| item | rooms it's placed or lying in | `room_placed_items`, `room_floor_items` |
| item | where its limited copies are | `item_ownership` |
| item | exits it unlocks (keys) | `room_exits` with a key exit type, `par1` |
| monster | lairs that make it, the room it's the NPC of | the lair rule in smt's `monster loc` |
| spell | monsters that cast it, attacks that use it, items that teach, cast or negate it | `monster_spells`, `monster_attacks` (spell kind), `item_abilities` (Link to Spell, One Time Cast…), `item_negates` |
| spell | classes that can cast it | `spells.magery`/`magelvl` against `classes.magery`/`magelvl` |
| class / race | items limited to it | `item_classes`, `item_races` |
| shop | the rooms it's in | `rooms.shopnum` |
| room | rooms with exits to it | the MudPlay set's exit columns (see [Rooms and maps](#rooms-and-maps-from-the-mudplay-set)) |
| character | the gang they're in | `characters.gang` → `gangs` |

**Refresh.** The server writes the world as it runs, so the snapshot gets old. The header shows "loaded 14:02". A **Reload** button (`POST /api/reload`) rebuilds the snapshot. `--reload <secs>` rebuilds it on a timer. A reload builds a new snapshot and swaps it in (`ArcSwap`/`RwLock<Arc<World>>`), so pages keep working while it builds.

**Content and live state.** The schema separates the world as shipped from what play changes (`room_state`, `shop_stock`, `monster_state`, `active_monsters`, characters). The views keep them apart too. Live fields are labelled **live** and dated by the snapshot: copies of a limited item in play, shop stock, monsters alive now, coins on the floor.

### 3. Turning codes into words

Every integer code or bit field goes through silvermere-types' name tables: `ITEM_TYPES`, `WORN_LOCATIONS`, `WEAPON_TYPES`, `ARMOUR_TYPES`, `MONSTER_TYPES`, `ALIGNMENTS`, `FOLLOW_TYPES`, `SPELL_TYPES`, `SPELL_TARGETS`, `RESIST_TYPES`, `MAGERY_TYPES`, `ROOM_TYPES`, `SHOP_TYPES`, `EXIT_TYPES`, `DIRECTION_NAMES`, `CURRENCY_NAMES`, `ABILITY_NAMES`, `GANG_HOUSES`, `HAIR_*`, `EYE_COLOURS`, and so on. Rules for the views:

- **References become links**, never bare numbers: item, monster, spell, class, race, shop, room. A missing target shows as `#123 (missing)`, as smt already does.
- **Abilities are a list of `Name +value`.** Where the value is itself a reference (Link to Spell, One Time Cast, Cast on ending, Remove spell, Terminate Spell, Spell Immunity…), it's shown as a link to the spell. That list lives next to `ABILITY_NAMES` in one table so the CLI and the web share it.
- **Message numbers show the message's text**: `messages.text0/1/2` for the actor, the target and the room, so an attack reads "You **slash** the orc", not "hitmsg 214".
- **Text-block numbers show the block's text**, with its parts joined in order: a class's level titles, a monster's talk text, a room's command text.
- **Coins** use smt's wealth summary (`12.34p`). **Flag words** become a list of chips with the set flags' names.
- Every detail page has a **Raw** disclosure at the bottom with the record's columns as stored, for debugging. It's closed by default.

### 4. HTTP API

It's all JSON and all `GET` except the reload. Lists return small summary rows. Detail returns the full view, with its cross-references in it.

```
GET  /api/meta                         snapshot time, backend, counts per tab, enum tables
GET  /api/search?q=rat                 across every tab: [{kind, id, name, hint}] (the jump box)
GET  /api/items?type=&worn=&q=&sort=   GET /api/items/{n}
GET  /api/monsters?type=&align=&q=     GET /api/monsters/{n}
GET  /api/spells?magery=&q=            GET /api/spells/{n}
GET  /api/classes                      GET /api/classes/{n}   GET /api/classes/{n}/exp?race={r}
GET  /api/races                        GET /api/races/{n}
GET  /api/shops?type=                  GET /api/shops/{n}
GET  /api/maps                         GET /api/maps/{map}/rooms?q=   GET /api/rooms/{map}/{room}
GET  /api/characters                   GET /api/characters/{id}
GET  /api/gangs                        GET /api/gangs/{id}
GET  /api/help?q=                      GET /api/help/{id}
POST /api/reload
```

Filtering, sorting and paging are done on the server against the snapshot, so the browser never has to hold every item. Lists are small enough that the default is "everything, sorted by number", and paging only starts past 500 rows.

## The page

### Layout

```
┌──────────────────────────────────────────────────────────────────────────┐
│ silvermere · world @ postgres 127.0.0.1   [ jump to… (/) ]  loaded 14:02 ⟳ │
├──────────────────────────────────────────────────────────────────────────┤
│ Characters │ Items │ Monsters │ Rooms │ Shops │ Spells │ Classes │ Races │ Gangs │ Help │
├───────────────────────────────┬──────────────────────────────────────────┤
│ [filter chips] [search…]      │  Detail of the selected entry            │
│ ┌───┬─────────────┬────┬───┐  │  ─ header: name, number, key facts       │
│ │ # │ Name        │ XP │HP │  │  ─ sections (cards)                      │
│ │ … │ sortable    │    │   │  │  ─ "Where from / used by" cross-refs     │
│ └───┴─────────────┴────┴───┘  │  ─ ▸ Raw record                          │
└───────────────────────────────┴──────────────────────────────────────────┘
```

- **Tabs** run across the top, one per kind, with a count badge. On narrow screens they scroll sideways.
- **List and detail side by side** on wide screens. The list stays put while you click through entries. On narrow screens the detail opens over the list, with a back arrow.
- **Every view has an address** (`#/monsters/112`, `#/rooms/1/14`, `#/items?type=weapon&q=sword`), so back and forward work, and a link can be bookmarked or pasted into Discord.
- **The jump box** (press `/` to focus it) searches every tab at once and opens the result.
- Clicking any link to another entry switches tab and opens that entry, so you can follow a chain like item → monster that drops it → its lair room → the exits from that room.
- Light and dark themes follow the system. The colour tokens are taken from `silvermere-web/src/style.css` so the two sites look related.

### What each tab shows

**Characters.** List: name, race, class, level, experience, map/room, last on, gang. Detail:
- *Sheet*: the six stats as base → current, HP, mana or kai, energy, MR, encumbrance (wgt/maxwgt), AC, DR, the skills (perception, stealth, thievery, traps, picklocks, tracking, martial arts, spellcasting).
- *Progress*: experience, experience to the next level (silvermere-rules, as smt does), lives, character points unspent and total, time played, last on, last death.
- *Equipment*: worn items by slot, the wielded weapon, inventory (with uses), key ring. All of them are links.
- *Magic*: spellbook, spells in effect now (with rounds left), abilities.
- *Money*: coins carried, bank books (bank, balance, loan).
- *Social*: gang, title, appearance (hair, eyes), description and registry (MajorMUD Plus), evil points, alignment.
- *Location*: the room (a link) and the trail of recent rooms.
- Never shown: `suicpw`, the account's `password_hash` and email.

**Items.** Filters copy MudCentral's menus: type (weapon, armour, key, light, food, scroll…), worn slot (head, torso, finger…), weapon type (1H/2H blade or blunt…), armour type, "limited only", class or race restriction. The list's columns depend on the filter. For weapons: damage min–max, speed, accuracy, strength required, price. For armour: AC/DR, slot, weight. Detail:
- *Stats*: what's relevant to the type, abilities as chips, classes and races allowed (or "any"), spells negated.
- *Description*, and the *hidden description* along with the detect power needed to see it.
- *Combat text*: hit and miss messages, and the destroy message.
- *Where to get it*: shops (with price at Charm 50 and what the shop pays, stock now), monster drops (with %), rooms (placed, lying, hidden), chests (container items whose contents include it).
- *Limited*: copies allowed, how many are in play (live), and where each copy is (room, character or monster).

**Monsters.** Filters: type, alignment, undead, group role, XP range, "has lair", "is an NPC". List: number, name, kill XP, HP, AC/DR, energy, alignment. Detail:
- *Combat*: HP and regeneration, AC/DR, MR, backstab defence, energy, a table of the attacks (kind, accuracy, chance, damage, energy, spell on hit, with the attack's message text), the spells it casts (with chance and level).
- *Loot*: its weapon and worn item, items carried (with %), most cash.
- *Behaviour*: follows %, group role and size, charm level, generation index, most alive, regeneration hours, the spells cast when it's created and when it dies.
- *Where*: lair rooms that make it, the room it's the NPC of, and how many are alive now with the last kill (live).
- *Talk*: its talk and random text blocks.

**Rooms.** Map by map, built from the MudPlay set (see [Rooms and maps](#rooms-and-maps-from-the-mudplay-set)). Pick a map (the list shows each map's number, room count and most common room name, as `smt map list` does; the world records no map names). Then search or pick the room number, or type `1/14` straight into the jump box. Detail:
- *The room as the player sees it*: name (from the set) and description lines (from the database), with the exits listed as in the game.
- *Exits*: direction → target room (a link), with the set's own wording of the exit: `Door [21 picklocks/strength]`, `Item: 191` (the key item, as a link), `Cast: pre-0, post-1257` (the spell, as a link), `Toll: 10000`, `Trap, 400 damage`, `Text: go path, follow trail`, `Hidden/Searchable`.
- *Contents*: the NPC (a link), items placed by the sysop (the set's `Placed`). From the database, live: monsters standing here now, items on the floor and hidden ones, coins lying here.
- *Generation*: the set's lair summary (`(Max 2): 802,832,882,923,[29-13-13-2]`), shown as the most monsters, the monsters as links and the group index. Next to it, the lair group's averages from the set's `Lairs.json`: exp, damage (physical and spell), HP, AC, DR, MR, the number of lairs in the group, the average walk between them.
- *Specials*: shop or bank or trainer (a link), room command text, room spell, light, regeneration delay. From the database: gang house, pick-trap spell, death room and hang-up room.
- *Linked from*: rooms with exits leading here.
- *Phase 2*: a small graph of the map around this room (rooms within three exits), drawn with SVG from the exits. A whole-map view comes later, if a map's layout can be worked out well enough. (Superseded 2026-12-17 by the Map tab, described next.)

**Map.** Built 2026-12-17. The rooms on a grid, north up, one floor at a time, drawn on a `<canvas>` with d3's zoom (d3 7.9.0, embedded like the other assets). The layout is MudPlay's (`Game/Map/BfsMapper.cs`), ported to Rust in `src/web/map.rs` so it runs on the server and is tested with the rest: a breadth-first walk placing each room at the free cell where most of its exits line up, tunnelling a path under a foreign structure, a refining pass, and retries from central rooms while exits bend. Up and down aren't followed; cast exits into one-way pockets and text exits to other floors aren't either. Each area is always laid out from its best-connected room, and the layouts are cached per snapshot. How the exits are sorted into lines (adjacent, dashed bridge, stub; trap halves, action, hidden, spell bar, one-way arrow) and the colours follow MudPlay's `Controls/MapControl.cs`. Not ported: MudPlay's TBInfo teleport re-hinting, which only changes how a floor is worked out for portals it finds through text blocks.

- `GET /api/map/{map}/{room}`: the layout with the room in it, `focus` the room. `GET /api/map/{map}`: around the map's best-connected room.
- Clicking a room picks it (`#/map/1/14`); the panel lists its exits, which pick their rooms, and links to its Rooms page. The tab keeps its place while other tabs are shown, and a room page's **Show on map** opens it there, in the middle.

**Shops.** Filters: type (shop, bank, trainer, gang shop…). Detail: description, markup, where it is (rooms), the stock table (item link, price at Charm 50, max quantity, in stock now, restock time, amount and chance). Trainers show their class and level range.

**Spells.** Grouped like MudCentral's spells pages: by magic school (Mage, Priest, Druid, Bard, Kai), with the school as a sub-tab inside the tab. List: name, short name (the command), level, mana, magery level, type, target. Detail: the cast message text, what it does worked out from minval/maxval/mininc/maxinc and the duration fields. That formula comes out as a sentence and a small table by level: *"17–35 damage, +1 max per 2 levels to a cap of 60"*. Also element, resistance, difficulty, its abilities, and its cross-references (classes that can cast it, monsters that cast it, items that teach or cast or negate it).

**Classes.** List: name, magery, weapons, armour, combat, exp%. Detail: HP per level, the magic school and level, the best weapon and armour classes, abilities, *level titles* (from the titles text block), the spells it can cast (from the cross-reference), items limited to it, trainers for it, and an *experience table* for a race picked from a list: the total and the step for each level to 50, worked out on the server with the engine's formula.

**Races.** List: name, exp%, HP bonus, base CP. Detail: a stat table (min and max for each of the six stats), abilities, items limited to it.

**Gangs.** List: name, leader, members, experience, founded. Detail: members (characters whose `gang` matches), flags, the gang house if it has one.

**Help.** The `help_topics` table: searchable, one topic per entry, with the text shown as the game shows it. Social actions (`actions`) can go in here as a second list.

### ANSI and MajorMUD colour codes

Room, item and monster text, help text and text blocks can hold colour codes. They're drawn as coloured spans, not shown as raw escapes. The same converter will later draw the `data/assets` `.ANS` files.

## Data outside the database

The database has nearly everything. What `silvermere-lua/data/assets` has besides:

| Files | What they are | Plan |
|---|---|---|
| `WCCMMHLP.MSG`, `WCCTEXT.MSG`, `WCCMMUD.MSG` … | help, text blocks, messages | already imported into `help_topics`, `text_blocks`, `messages`: use the database |
| `WCC*.HSE` (47), `*.STA`, `*.BAN`, `*.EMB` | room description files for gang houses, statues, banners and emblems | phase 3: shown on the room or gang they belong to, read from a `--assets <dir>` folder |
| `WCC*.STO` | room-description overrides | phase 3, as above |
| `WCCMAPN.ANS` | the ANSI map screen | phase 3: drawn through the ANSI converter |

## Rooms and maps from the MudPlay set

The Rooms tab's map structure comes from a MudPlay set (the folder `smt mudplay-set` writes), not from `rooms` and `room_exits`. The set is built by running the modules the server has loaded, from github.com/jyurkiw/silvermere-modules or wherever they came from. So it already holds the world as the server sees it, and the web page never has to load `scripts/packs` itself. NMR has also already put the exits and lairs into words, which is most of the work of making a room readable.

What comes from where, joined on `(map, room)`:

| From the set | From the database |
|---|---|
| `Rooms.json`: name, exits with their types in words, NPC, shop, command text, room spell, light, regeneration delay, placed items, lair summary | description lines (the set has none) |
| `Lairs.json`: averages per lair group | live state: monsters here now, floor and hidden items, coins |
| | gang house, pick-trap spell, death room, hang-up room, the raw room record |

- The set is read once, with the snapshot, and read again on **Reload**. `smt mudplay-set` writes a fresh set when the modules change, and Reload picks it up.
- The set's numbers in the exits (`Item: 191`, `Cast: … post-1257`), lairs and NPC column are parsed into links. Any text the parser doesn't know is shown as written.
- **With no set** (none configured, or the folder is missing), the Rooms tab falls back to the database's `rooms` and `room_exits`, with the exit types named from `EXIT_TYPES`. The header says which source is in use. Every other tab reads only the database.
- The set's `Info.json` (`Custom: "silvermere packs (smt mudplay-set)"`, its date) is shown in the Rooms tab, so it's clear how old the map data is.

## Mods: not shown yet

**Nothing from any mod is shown for now.** Mods (the script packs) keep their monsters, rooms and the rest in memory, not in the database, so the database's tabs show the stock world already. The Rooms tab hides the mods' rooms in the MudPlay set:

- A room row whose `(map, room)` isn't in the database's `rooms` table is a mod's room, and it's hidden.
- An exit to a hidden room is hidden too, so a stock room a mod gave a new exit doesn't lead anywhere invisible.
- A stock room a mod changed in other ways (a new name, a new NPC) shows the set's version. That's rare enough to live with. If it matters, `smt mudplay-set` can write a small side file listing the rows the mods added or changed, so they can be told apart exactly.

**Later (a TODO for silvermere-lua, not this tool):** mods get their own database access, with their own tables that they can write to. When that lands, each mod's tables are a namespace of their own, and smt's queries take them in with a `UNION` over the stock table and each mod's matching table. The views and the cross-reference index don't change; they just get more rows. At that point:

- A record from a mod carries a **mod badge** (`old_trade_road`).
- A **Stock / With mods** switch picks between the stock rows alone and the union.
- A **Mods** tab lists each mod's name, version, description, what it depends on and what it adds, with links to its records.
- The Rooms tab stops hiding the mods' rooms in the set.

## Writing (later)

v1 is read-only. smt's write commands exist (grant and remove items, add coins and xp, move a character), but the server keeps the world in memory and writes it back, so a change made while it's running is lost. A web button makes that much easier to do by accident than a CLI command does. If writing comes later:

- Behind `smt serve --allow-writes`, with a banner on every page.
- Only the actions smt already has, calling the same functions, each confirmed in a dialog that says the server must be stopped.
- Better: check whether the server is up first, then use its admin API while it's running and the database while it's stopped.

## Safety

- It binds to `127.0.0.1` by default. `--bind 0.0.0.0` must be asked for, and it prints a warning.
- It checks the `Host` header against the bound names, as `silvermere-web` does, so a page on another site can't reach it through DNS rebinding.
- It never sends the database password, password hashes, emails or suicide passwords. The `/api/meta` backend line shows the host and database name only.
- It's read-only: it only uses SELECTs. On PostgreSQL it can open its transactions `READ ONLY` to make sure.

## Testing

- **The view refactor**: the existing CLI tests must pass unchanged, which proves the views hold the same facts.
- **The set reader**: a small fixture set in `tests/` (a few rooms, one lair, one mod room with a stock room's exit to it). Tests check exit parsing (every exit form NMR writes), the join with the database's rooms, that the mod room and the exit to it are hidden, and the fallback with no set.
- **API tests**: `tests/web.rs` builds the axum router against the seeded SQLite world from `tests/common` and calls it in-process (`tower::ServiceExt::oneshot`) with no socket. They check each list, each detail, the cross-references (seed an item sold in a shop and dropped by a monster, and assert both show), 404s, and the secret fields' absence.
- The front end has no build step, so there's no JS test harness in v1. A short manual checklist goes in the README. Playwright can come later if the UI grows.
- CI runs on SQLite and PostgreSQL, as today.

## Phases

1. **Base and three tabs.** The `smt serve` command, the snapshot, reload, the API skeleton, the page shell (tabs, list and detail, routing, jump box, theme). The view refactor for monsters and items, then the Items, Monsters and Rooms tabs with the cross-reference index for drops, shops and lairs. The Rooms tab reads the MudPlay set (with the mods' rooms hidden), falling back to the database.
2. **The rest of the database.** Characters, Shops, Spells (with the formula sentences), Classes, Races, Gangs, Help. Message and text-block rendering, colour codes, the room neighbourhood graph.
3. **Outside the database.** The asset files (`--assets`).
4. **Mods**, once silvermere-lua gives them their own tables: the UNION queries, the badges, the Stock / With mods switch, the Mods tab.
5. **Maybe.** Writes (see above), a whole-map view, comparing two items or monsters side by side, CSV export of any list.

## Open questions

1. **Port**: 8470 is a placeholder. Is there a port silvermere already uses that this should avoid or sit next to?
2. **Characters for everyone?** It's local and only for the sysop, so it's shown in full. Should there ever be a player-safe mode (no characters, no live state) for a public copy, like `silvermere-web`'s export?
3. **Front end framework**: plain JS (recommended, matching `silvermere-web`'s `app.js`) or a small no-build library such as Preact + htm from a pinned CDN copy embedded in the binary. Plain JS is fine at this size. If the detail pages get complicated, Preact + htm is the next step up.
