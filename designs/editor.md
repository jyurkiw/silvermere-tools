# smt editor: changing things from the web page

Status, 2026-12-23: **characters are built** (steps 1 to 3 of the [order](#order)). **Everything with JSON waits** until the way from JSON into Lua has been settled and tried on packs that exist already; sections 2 and 3 are a first proposal for it.

`smt serve` shows a world. This adds changing it, one kind of thing at a time:

1. **Characters:** money, bank books, and giving items.
2. **Items** a pack makes.
3. **Monsters** a pack makes.

Zones come later, in a design of their own.

## Two kinds of thing, two places to save

| | Characters | Items and monsters |
|---|---|---|
| What they are | the game's live data | content |
| Saved to | the game database | JSON files in a pack |
| The server | **must be off** | may be running, but has to load the changed pack |
| Undo | none, so the page asks first | git |

## The server must be off

The server keeps the world in memory and writes it back as it runs, so a change made to a running server's database is lost, or half lost. There are two protections.

**A general warning.** Every page with an edit form says, at the top:

> You can't make edits to a server that is running. Stop it first.

It's always there, whether or not the server looks to be up. It names the database that would be changed.

**A refusal.** The server holds a lock on its database for as long as it runs (`WriterGuard` in `silvermere-db`; on PostgreSQL it's in the database, so it works through Docker). A save takes the same lock, reads the row again, writes, and lets go. If the lock is held, nothing is written and the page says the server is running. If the row isn't what the form was filled from, nothing is written either and the page shows the new values. A server started in the middle of a save can't take the lock, and says so.

The lock is only as good as the configuration: with `smt.toml` naming another database than the server's, the lock is free and the edit goes to the wrong world. That's the reason the warning names the database.

`smt character ... add`, `smt character ... set`, `smt item grant` and `smt item remove` take the lock too.

## Tables that resist editing

These are the tables a running server rewrites. The list is from its save queue (`enum Write` in `silvermere-db/src/persist.rs`), not from watching it.

| Table | What the game keeps there |
|---|---|
| `characters` and the `character_*` tables of its record | the whole character |
| `character_profiles`, `evil_points` | settings and evil points kept by account |
| `bank_books` | balances and loans |
| `gangs` and their tables | gangs |
| `active_monsters` and their tables | monsters alive now |
| `room_state`, `room_floor_items`, `room_monsters` | what's in each room now |
| `monster_state` | how many are alive, and when one last died |
| `shop_stock` | what's on the shelves |
| `item_ownership`, and `items.active` | who holds limited items, and how many are in play |
| `script_state`, `script_world_state`, the packs' own tables | what scripts save |
| `events` | the game's log |

**None of these gets a general form.** A field in one can be changed only through an action written for it, which goes through the lock. The first version has three such actions, all for characters, below. For everything else in the table, the page shows the values with no way to change them.

The list lives in one place in the code. A test compares it with the variants of `Write`, so that a new kind of write in the server has to be put on it or the test fails.

The stock content tables (`items`, `monsters`, `rooms` and the rest) aren't rewritten as the game runs, but the editor doesn't change them either: what's new goes in a pack.

## 1. Characters

Three actions on a character's page:

- **Money carried:** set each of the five coins, 0 to 4,294,967,295.
- **Bank books:** set the balance of a book the character already has. Loans are shown, not changed. Opening a new book is left to the game.
- **Give an item:** search by name or number, and say how many. It's `smt item grant`, so it keeps the rules that already has: free slots, the key ring for keys, weight carried, and the limit on limited items.

The weight a character carries is kept without the coins': the game adds those from the purse each time, so setting coins changes no other field.

**Items made by packs** aren't in the game database, only in the website's own, which has the packs run over it. Giving one looks it up there. Its number must be one the server has already settled in `ids.lock`; without that, the item is refused, since the number could come to mean something else.

**Next: levels.** A class's page is getting a table of the experience each level needs, by race. Setting a character's level will take its experience from the same function.

Character points, taking items away and everything else wait.

## 2. Items, and 3. monsters

### The files

One JSON file for each, in the pack's folder: `items/<id>.json` and `monsters/<id>.json`. The field names are the ones `sm.define.item` and commons' `build_monster` take today.

```json
{
  "id": "glowing_rapier",
  "like": "rapier",
  "name": "glowing rapier",
  "desc": ["A long, thin blade, made for the thrust."],
  "mindmg": 4, "maxdmg": 15, "speed": 1350, "accuracy": 3,
  "cost": 400, "currency": "Gold",
  "abilities": [{ "name": "Magical", "value": 1 }]
}
```

Monsters are the same, with their attacks, arrival and death lines, random names, greeting and ASK answers written as plain text. `build_monster` makes the messages from them, as it does for monsters written in Lua.

### Calling Lua

Anywhere a value goes, a file can name a Lua function instead:

```json
{ "$lua": "weapons/flame", "fn": "burn", "args": { "min": 2, "max": 6 } }
```

- `$lua` is a file of the pack, loaded with `sm.require`. A file of another pack is written in full: `"packs.commons.commons"`.
- `fn` is a function in the table that file returns.
- `args` is turned into a Lua table and passed as the one argument.
- It's called once, as the pack loads, and **what it returns takes the object's place.** For a value, that's the value. For something that happens later, such as a hit, it returns the function to run then.

Any key starting with `$` is kept for this. An unknown one stops the pack from loading, with the file's name in the error.

### What has to be built for it

- **Engine:** packs may hold `.json` files, the pack installer keeps them (it drops them today), and a script can read its own pack's. Nothing in the base game changes.
- **Commons:** a loader that reads a folder of these files, settles the `$lua` calls, and calls `sm.define.item` or `build_monster`.
- **smt:** the forms, and writing the files with their keys in a fixed order, so git shows only what changed.

### What can be edited

- Items and monsters in JSON files: yes.
- The ones written in Lua, and the stock ones: they can be looked at, or copied as the start of a new one. The editor never writes Lua.

Where a monster lives and where an item is sold stay in Lua until zones are designed.

## Turning it on

The page has no sign-in. Editing works only with `smt serve --edit`, and only when it listens on this machine alone (`127.0.0.1`); with any other address, `--edit` is refused at the start. Writes also need the page's own origin, so that another site open in the browser can't send one.

For items and monsters, `--edit` will need a packs folder: `[web] packs`, the local `silvermere-modules` checkout. Files are written there and never committed.

## smt's own settings

`--edit` also gives the page a Settings tab for `smt.toml`. It's neither of the two kinds above: it's a file smt reads when it starts, so it needs no lock, and git doesn't have it. The page writes only what changed, keeps the file's comments, and never sends the password back. The game server's own configuration has its admin page and isn't touched. **Built.**

## Order

Each step is a pull request:

1. The list of tables, the lock on `smt`'s existing commands, `--edit` and the warning. **Built.**
2. Money and bank books. **Built.**
3. Giving items, packs' items included. **Built.**
4. Settle how JSON becomes Lua, on some packs that exist already. Nothing below starts before that.
5. Engine: JSON files in packs.
6. Commons: the loader, with one item and one monster written by hand as JSON to try the format.
7. The item form.
8. The monster form.

## To decide

- Whether items and monsters save straight into the local `silvermere-modules` checkout. This design assumes so.
