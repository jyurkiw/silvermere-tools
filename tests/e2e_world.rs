//! The world the browser tests (`e2e/`) run against. Not a test of its own: ignored, and
//! run by the Playwright setup as
//!
//! ```text
//! SMT_E2E_OUT=<dir> cargo test --test e2e_world -- --ignored --exact write_e2e_world
//! ```
//!
//! which writes `<dir>/world.db` (SQLite), `<dir>/smt.toml` pointing at it, a MudPlay set in
//! `<dir>/set` and two script packs, which define nothing, in `<dir>/scripts`.
//!
//! The world, map 1 north up:
//!
//! ```text
//!   Mercenary Camp 1/2 (lair: mercenary)
//!          |
//!   Helfgrim's Blades 1/1 (Sword Shop) -- Guard Post 1/4 -hidden- Quiet Lane 1/3
//!                                            |  door west, trap south, up to 2/1
//!                                         Trap Hall 1/5
//! ```
//!
//! and map 2: Watchtower 2/1, down to the Guard Post.

mod common;

use common::{V, World, world};
use serde_json::json;

async fn seed(w: &World) {
    // items: a weapon, an armour, a buy-only dagger, a limited ring, a key
    for (n, name, ty, cost, cur, extra) in [
        (
            64,
            "longsword",
            1,
            12,
            2,
            vec![
                ("wpntype", V::I(2)),
                ("mindmg", V::I(3)),
                ("maxdmg", V::I(12)),
            ],
        ),
        (
            65,
            "leather armour",
            0,
            30,
            1,
            vec![("worn", V::I(2)), ("ac", V::I(3))],
        ),
        (
            70,
            "dagger",
            1,
            10,
            0,
            vec![("mindmg", V::I(1)), ("maxdmg", V::I(4))],
        ),
        (80, "opal ring", 2, 5, 3, vec![("limit_copies", V::I(2))]),
        (90, "iron key", 6, 1, 0, vec![]),
    ] {
        let mut cols = vec![
            ("number", V::I(n)),
            ("name", V::T(name)),
            ("item_type", V::I(ty)),
            ("cost", V::I(cost)),
            ("currency", V::I(cur)),
            ("weight", V::I(10)),
            ("charges", V::I(-1)),
            ("desc0", V::T("Well made.")),
        ];
        cols.extend(extra);
        w.insert("items", &cols).await;
    }
    // monsters: one in a lair and a random spawn, one nothing makes
    for (n, name, exp) in [(20, "mercenary", 50), (21, "lost ghost", 5)] {
        w.insert(
            "monsters",
            &[
                ("number", V::I(n)),
                ("name", V::T(name)),
                ("exp", V::I(exp)),
                ("level", V::I(3)),
                ("maxhp", V::I(40)),
            ],
        )
        .await;
    }
    w.insert(
        "monster_items",
        &[
            ("monster", V::I(20)),
            ("slot", V::I(0)),
            ("item", V::I(64)),
            ("pct", V::I(50)),
        ],
    )
    .await;
    // a class, two races, a spell the class learns and one nobody does
    w.insert(
        "classes",
        &[
            ("number", V::I(1)),
            ("name", V::T("Mage")),
            ("exp", V::I(40)),
            ("magery", V::I(1)),
            ("magelvl", V::I(3)),
        ],
    )
    .await;
    for (n, name, exp) in [(1, "Elf", 25), (2, "Gnome", -10)] {
        w.insert(
            "races",
            &[
                ("number", V::I(n)),
                ("name", V::T(name)),
                ("exp", V::I(exp)),
            ],
        )
        .await;
    }
    for (n, name, cmd, level) in [
        (1, "magic missile", "mmis", 1),
        (2, "forgotten word", "fwor", 2),
    ] {
        w.insert(
            "spells",
            &[
                ("number", V::I(n)),
                ("name", V::T(name)),
                ("shortnm", V::T(cmd)),
                ("magery", V::I(if n == 1 { 1 } else { 4 })),
                ("magelvl", V::I(1)),
                ("level", V::I(level)),
            ],
        )
        .await;
    }
    // shops: swords (the dagger buy-only), a trainer, a gang shop
    for (n, name, ty, markup) in [
        (5, "Sword Shop", 1, 100),
        (6, "Mage Training Room", 8, 300),
        (9, "Gang Stall", 11, 0),
    ] {
        w.insert(
            "shops",
            &[
                ("number", V::I(n)),
                ("name", V::T(name)),
                ("shop_type", V::I(ty)),
                ("markup", V::I(markup)),
                ("trainclass", V::I(if ty == 8 { 1 } else { 0 })),
                ("minlevel", V::I(1)),
                ("maxlevel", V::I(10)),
            ],
        )
        .await;
    }
    for (slot, item, max, time, num, pct) in [(0, 64, 32, 240, 2, 99), (1, 70, 0, 0, 0, 0)] {
        w.insert(
            "shop_items",
            &[
                ("shop", V::I(5)),
                ("slot", V::I(slot)),
                ("item", V::I(item)),
                ("maxqty", V::I(max)),
                ("regentime", V::I(time)),
                ("regennum", V::I(num)),
                ("regenpct", V::I(pct)),
            ],
        )
        .await;
    }
    w.insert(
        "shop_stock",
        &[("shop_id", V::I(5)), ("slot", V::I(0)), ("qty", V::I(29))],
    )
    .await;
    // rooms
    for (map, room, name, cols) in [
        (
            1,
            1,
            "Helfgrim's Blades",
            vec![("room_type", V::I(1)), ("shopnum", V::I(5))],
        ),
        (
            1,
            2,
            "Mercenary Camp",
            vec![
                ("room_type", V::I(3)),
                ("genmonster", V::I(20)),
                ("maxmonsters", V::I(2)),
            ],
        ),
        (1, 3, "Quiet Lane", vec![]),
        (1, 4, "Guard Post", vec![("genmonster", V::I(20))]),
        (1, 5, "Trap Hall", vec![]),
        (2, 1, "Watchtower", vec![]),
    ] {
        let mut all = vec![
            ("map", V::I(map)),
            ("room", V::I(room)),
            ("name", V::T(name)),
            ("desc0", V::T("A plain room.")),
        ];
        all.extend(cols);
        w.insert("rooms", &all).await;
    }
    let id =
        |map: i64, room: i64| format!("SELECT id FROM rooms WHERE map = {map} AND room = {room}");
    // slots: 0 north, 1 south, 2 east, 3 west, 8 up, 9 down
    let exits: [(i64, i64, i64, i64, i64, i64, i64); 9] = [
        // (map, room, slot, target, type, par1, par2)
        (1, 1, 0, 2, 0, 0, 0),
        (1, 1, 2, 4, 0, 0, 0),
        (1, 2, 1, 1, 0, 0, 0),
        (1, 4, 3, 1, 7, 2, -20), // a locked door, bonus -20
        (1, 4, 2, 3, 6, 2, 0),   // hidden, needs searching
        (1, 4, 1, 5, 9, 30, 0),  // a trap, 30 damage, armed
        (1, 4, 8, 1, 0, 0, 0),   // up (to 2/1 in the set)
        (1, 3, 3, 4, 0, 0, 0),
        (1, 5, 0, 4, 0, 0, 0),
    ];
    for (map, room, slot, target, ty, par1, par2) in exits {
        let room_id = w.int(&id(map, room)).await;
        w.insert(
            "room_exits",
            &[
                ("room_id", V::I(room_id)),
                ("slot", V::I(slot)),
                ("direction", V::I(slot)),
                ("target", V::I(target)),
                ("exit_type", V::I(ty)),
                ("par1", V::I(par1)),
                ("par2", V::I(par2)),
            ],
        )
        .await;
    }
    let tess = w
        .character(
            "Tess",
            "Quill",
            &[
                ("level", V::I(3)),
                ("class", V::I(1)),
                ("race", V::I(1)),
                ("title", V::T("\x1b[1;31mThe Red\x1b[0m")),
                ("exprem", V::I(5000)),
                ("lastdate", V::I(1_700_000_000)),
                ("gang", V::T("Night Owls")),
                ("evil", V::I(35)),
                ("hairlen", V::I(2)),
                ("haircol", V::I(3)),
                ("eyecol", V::I(4)),
                ("map", V::I(1)),
                ("room", V::I(1)),
                ("weapon", V::I(70)),
                ("hp", V::I(18)),
                ("maxhp", V::I(24)),
                ("maxmana", V::I(20)),
                ("mana", V::I(12)),
                ("basstr", V::I(40)),
                ("str", V::I(42)),
                ("perception", V::I(15)),
                ("lives", V::I(15)),
                ("cp", V::I(2)),
                ("totalcp", V::I(12)),
                ("lifemins", V::I(1500)),
                ("gold", V::I(3)),
            ],
        )
        .await;
    // a character's gear, magic, trail and description
    let account = w
        .int(&format!(
            "SELECT account_id FROM characters WHERE id = {tess}"
        ))
        .await;
    for (table, cols) in [
        (
            "character_inventory",
            vec![("slot", V::I(0)), ("item", V::I(70)), ("uses", V::I(0))],
        ),
        (
            "character_keys",
            vec![("slot", V::I(0)), ("item", V::I(90)), ("uses", V::I(0))],
        ),
        (
            "character_worn",
            vec![("slot", V::I(11)), ("item", V::I(65)), ("uses", V::I(0))],
        ),
        (
            "character_spellbook",
            vec![("slot", V::I(0)), ("spell", V::I(1))],
        ),
        (
            "character_spells_cast",
            vec![
                ("slot", V::I(0)),
                ("spell", V::I(1)),
                ("value", V::I(7)),
                ("rounds", V::I(4)),
            ],
        ),
        (
            "character_trail",
            vec![("slot", V::I(0)), ("map", V::I(1)), ("room", V::I(2))],
        ),
    ] {
        let mut all = vec![("character_id", V::I(tess))];
        all.extend(cols);
        w.insert(table, &all).await;
    }
    w.insert(
        "character_descriptions",
        &[
            ("account_id", V::I(account)),
            ("text", V::T("A \x1b[32mgreen-cloaked\x1b[0m mage.")),
            ("approved", V::B(true)),
            ("updated", V::I(1_700_000_000)),
        ],
    )
    .await;
    // gangs: one with two members, one disbanded
    for (name, leader, exp, created, members, flags) in [
        ("Iron Wolves", "Bram", 125_000, 1_709_942_400, 2, 0),
        ("Lost Ghosts", "Nobody", 40, 0, 0, 5),
    ] {
        w.insert(
            "gangs",
            &[
                ("key", V::S(name.to_uppercase())),
                ("name", V::T(name)),
                ("exp", V::I(exp)),
                ("leader", V::T(leader)),
                ("created", V::I(created)),
                ("members", V::I(members)),
                ("flags", V::I(flags)),
            ],
        )
        .await;
    }
    for (first, last, level) in [("Bram", "Ironside", 7), ("Wren", "Ashby", 4)] {
        w.character(
            first,
            last,
            &[
                ("gang", V::T("Iron Wolves")),
                ("level", V::I(level)),
                ("class", V::I(1)),
                ("race", V::I(1)),
            ],
        )
        .await;
    }
    // Bram has an account at the bank, for the edit form
    let bram = w
        .int("SELECT account_id FROM characters WHERE firstname = 'Bram'")
        .await;
    w.insert(
        "bank_books",
        &[
            ("account_id", V::I(bram)),
            ("userid", V::T("bram")),
            ("bank", V::I(5)),
            ("balance", V::I(700)),
        ],
    )
    .await;
    // help: two made-up topics (one with colour) and the end mark, a social action
    for (words, text) in [
        (
            "Rest Sleep",
            "Rest to heal.\r\n\x1b[1;31mCareful:\x1b[0m a sleeper is easy prey.\r\nUse {talk_char}rest.",
        ),
        ("Torches", "A lit torch shows the way. Rest by one."),
        ("Help ?", "the end"),
    ] {
        w.insert(
            "help_topics",
            &[("words", V::T(words)), ("text", V::T(text))],
        )
        .await;
    }
    w.insert("actions", &[("name", V::T("bow")), ("targets", V::I(3))])
        .await;
    let bow = w.int("SELECT id FROM actions WHERE name = 'bow'").await;
    for (slot, text) in [
        (0, "You bow deeply."),
        (2, "You bow to %s."),
        (3, "\x1b[1;33m%s bows to you.\x1b[0m"),
    ] {
        w.insert(
            "action_texts",
            &[
                ("action_id", V::I(bow)),
                ("slot", V::I(slot)),
                ("text", V::T(text)),
            ],
        )
        .await;
    }
}

/// The set: the same rooms as the server would export them, with the way up to map 2.
fn set(dir: &std::path::Path) {
    let room = |m: i64, r: i64, name: &str, shop: i64, lair: &str, ex: &[(&str, &str)]| {
        let mut v = json!({"Map Number": m, "Room Number": r, "Name": name, "Light": 0,
            "Shop": shop, "NPC": 0, "CMD": 0, "Spell": 0, "Lair": lair, "Delay": 5,
            "Placed": "\u{0}"});
        for d in ["N", "S", "E", "W", "NE", "NW", "SE", "SW", "U", "D"] {
            v[d] = json!("0");
        }
        for (d, to) in ex {
            v[*d] = json!(to);
        }
        v
    };
    let rooms = json!([
        room(
            1,
            1,
            "Helfgrim's Blades",
            5,
            "\u{0}",
            &[("N", "1/2"), ("E", "1/4")]
        ),
        room(
            1,
            2,
            "Mercenary Camp",
            0,
            "(Max 2): 20,[1-1-5-2]",
            &[("S", "1/1")]
        ),
        room(1, 3, "Quiet Lane", 0, "\u{0}", &[("W", "1/4")]),
        room(
            1,
            4,
            "Guard Post",
            0,
            "\u{0}",
            &[
                ("W", "1/1 (Door)"),
                ("E", "1/3 (Hidden/Searchable)"),
                ("S", "1/5 (Trap)"),
                ("U", "2/1"),
            ]
        ),
        room(1, 5, "Trap Hall", 0, "\u{0}", &[("N", "1/4")]),
        room(2, 1, "Watchtower", 0, "\u{0}", &[("D", "1/4")]),
    ]);
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("Rooms.json"), rooms.to_string()).unwrap();
    std::fs::write(
        dir.join("Lairs.json"),
        json!([{"GroupIndex": "1-1-5", "AvgExp": 150}]).to_string(),
    )
    .unwrap();
    std::fs::write(
        dir.join("Info.json"),
        json!([{"Custom": "e2e set"}]).to_string(),
    )
    .unwrap();
}

/// Two packs: `forge` with a README, and `anvil` without one.
fn packs(dir: &std::path::Path) {
    // a run before may have left its changes
    let _ = std::fs::remove_dir_all(dir);
    for (path, text) in [
        (
            "forge/pack.toml",
            "name = \"forge\"\nversion = \"0.2.0\"\ndescription = \"Keys made of bone\"\n\
             requires = \">=1\"\ndepends = [\"anvil\"]\n",
        ),
        (
            "forge/README.md",
            "# The forge\n\n<!-- a note -->\nMakes *keys*: see [the site](https://example.com/).\n\n\
             | Item | Cost |\n|---|---|\n| bone key | 5 |\n\n\
             ```lua\nsm.define.item{ id = 'bone_key', like = 90, name = 'a key with a name as long as it takes to be too wide' }\n```\n\n\
             <img src=x onerror=\"document.title='no'\">\n",
        ),
        (
            "anvil/pack.toml",
            "# the anvil\nname = \"anvil\"\nversion = \"0.1.0\"\nrequires = \">=1\"\n\n\
             [settings]\nweight = 90 # stone\n",
        ),
    ] {
        let p = dir.join("packs").join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
}

#[tokio::test]
#[ignore = "run by the Playwright setup to write the browser tests' world"]
async fn write_e2e_world() {
    let out = std::path::PathBuf::from(
        std::env::var("SMT_E2E_OUT").expect("SMT_E2E_OUT: where to write the world"),
    );
    std::fs::create_dir_all(&out).unwrap();
    let w = world().await;
    assert!(
        w.db.url().starts_with("sqlite:"),
        "the browser tests' world is SQLite: unset SILVERMERE_DATABASE_URL"
    );
    seed(&w).await;
    let db = out.join("world.db");
    let _ = std::fs::remove_file(&db);
    let path = db.display().to_string().replace('\\', "/");
    sqlx::query(sqlx::AssertSqlSafe(format!("VACUUM INTO '{path}'")))
        .execute(&w.db.pool())
        .await
        .unwrap();
    std::fs::write(
        out.join("smt.toml"),
        format!("database = \"sqlite\"\n[sqlite]\npath = '{path}'\n"),
    )
    .unwrap();
    set(&out.join("set"));
    packs(&out.join("scripts"));
}
