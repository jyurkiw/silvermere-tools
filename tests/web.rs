//! `smt serve`: the JSON API, called in-process against a seeded world, with and without a
//! MudPlay set.

mod common;
use common::{V, World, world};

use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use serde_json::{Value, json};
use silvermere_tools::web::{App, router};
use tower::ServiceExt;

/// A small world: a longsword sold in a shop room and carried by a mercenary, whose lair is
/// north of the shop; a stock room east of the lair; a character with secrets.
async fn armoury() -> World {
    let w = world().await;
    w.insert(
        "items",
        &[
            ("number", V::I(64)),
            ("name", V::T("longsword")),
            ("item_type", V::I(1)),
            ("wpntype", V::I(2)),
            ("mindmg", V::I(3)),
            ("maxdmg", V::I(12)),
            ("cost", V::I(12)),
            ("currency", V::I(2)),
            ("weight", V::I(90)),
            ("charges", V::I(-1)),
        ],
    )
    .await;
    w.insert(
        "shops",
        &[
            ("number", V::I(5)),
            ("name", V::T("Sword Shop")),
            ("markup", V::I(100)),
        ],
    )
    .await;
    w.insert(
        "shop_items",
        &[
            ("shop", V::I(5)),
            ("slot", V::I(0)),
            ("item", V::I(64)),
            ("maxqty", V::I(32)),
        ],
    )
    .await;
    w.insert(
        "shop_stock",
        &[("shop_id", V::I(5)), ("slot", V::I(0)), ("qty", V::I(29))],
    )
    .await;
    w.insert(
        "monsters",
        &[
            ("number", V::I(20)),
            ("name", V::T("mercenary")),
            ("exp", V::I(50)),
            ("level", V::I(3)),
            ("maxhp", V::I(40)),
        ],
    )
    .await;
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
    for (room, name, cols) in [
        (
            1,
            "Helfgrim's Blades",
            vec![("room_type", V::I(1)), ("shopnum", V::I(5))],
        ),
        (
            2,
            "Mercenary Camp",
            vec![
                ("room_type", V::I(3)),
                ("genmonster", V::I(20)),
                ("maxmonsters", V::I(2)),
            ],
        ),
        (3, "Quiet Lane", vec![]),
    ] {
        let mut all = vec![
            ("map", V::I(1)),
            ("room", V::I(room)),
            ("name", V::T(name)),
            ("desc0", V::T("A room.")),
        ];
        all.extend(cols);
        w.insert("rooms", &all).await;
    }
    let shop = w
        .int("SELECT id FROM rooms WHERE map = 1 AND room = 1")
        .await;
    w.insert(
        "room_exits",
        &[
            ("room_id", V::I(shop)),
            ("slot", V::I(0)),
            ("direction", V::I(0)),
            ("target", V::I(2)),
        ],
    )
    .await;
    w.character(
        "Tess",
        "Quill",
        &[("suicpw", V::T("hunter2-suicide")), ("level", V::I(3))],
    )
    .await;
    w
}

struct Client(axum::Router);

impl Client {
    async fn new(w: &World, set: Option<std::path::PathBuf>) -> Self {
        Self::with(w, set, None).await
    }

    async fn with(
        w: &World,
        set: Option<std::path::PathBuf>,
        assets: Option<std::path::PathBuf>,
    ) -> Self {
        let target = w.web_target();
        silvermere_tools::webdb::build("test", &target, w.scripts.as_deref())
            .await
            .unwrap();
        let app = App::new(
            target,
            w.scripts.clone(),
            "test".into(),
            set,
            assets,
            None,
            None,
        )
        .await
        .unwrap();
        Client(router(app))
    }

    async fn call(&self, req: Request<Body>) -> (StatusCode, String) {
        let res = self.0.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let body = to_bytes(res.into_body(), usize::MAX).await.unwrap();
        (status, String::from_utf8(body.to_vec()).unwrap())
    }

    async fn get(&self, path: &str) -> Value {
        let (status, body) = self
            .call(Request::get(path).body(Body::empty()).unwrap())
            .await;
        assert_eq!(status, StatusCode::OK, "GET {path}: {body}");
        assert!(!body.contains("hunter2"), "a secret in GET {path}");
        serde_json::from_str(&body).unwrap()
    }

    async fn status(&self, path: &str) -> StatusCode {
        self.call(Request::get(path).body(Body::empty()).unwrap())
            .await
            .0
    }
}

#[tokio::test]
async fn an_item_shows_where_to_get_it() {
    let w = armoury().await;
    let c = Client::new(&w, None).await;
    let list = c.get("/api/items?type=1&q=sword").await;
    assert_eq!(list[0]["name"], "longsword");
    assert_eq!(list[0]["dmg"], "3-12");
    assert_eq!(c.get("/api/items?type=0").await, json!([]));
    // weapon type: 2 is 1-Handed Sharp
    assert_eq!(list[0]["wpn"], "1-Handed Sharp");
    assert_eq!(c.get("/api/items?type=1&wpn=2").await[0]["id"], 64);
    assert_eq!(c.get("/api/items?type=1&wpn=0").await, json!([]));
    // ignored for anything but weapons
    assert_eq!(c.get("/api/items?wpn=0").await[0]["id"], 64);

    let item = c.get("/api/items/64").await;
    assert_eq!(item["weapon"]["min"], 3);
    assert_eq!(item["cost"]["value"], "12.00g");
    let shop = &item["where"]["shops"][0];
    assert_eq!(shop["shop"]["name"], "Sword Shop");
    assert_eq!(shop["rooms"][0]["name"], "Helfgrim's Blades");
    assert_eq!(shop["stock"], 29);
    // 12 gold at a 100% markup, Charm 50: 24 * (110 - 10) / 100
    assert_eq!(shop["price"], "24.00g");
    let drop = &item["where"]["drops"][0];
    assert_eq!(drop["monster"]["name"], "mercenary");
    assert_eq!(drop["pct"], 50);
    assert_eq!(item["raw"]["name"], "longsword");
}

#[tokio::test]
async fn a_monster_shows_its_lairs_and_loot() {
    let w = armoury().await;
    let c = Client::new(&w, None).await;
    let m = c.get("/api/monsters/20").await;
    assert_eq!(m["xp"], 150);
    assert_eq!(m["carried"][0]["item"]["name"], "longsword");
    assert_eq!(m["lairs"][0]["room"], 2);
    let list = c.get("/api/monsters?lair=1").await;
    assert_eq!(list.as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn rooms_from_the_database_without_a_set() {
    let w = armoury().await;
    let c = Client::new(&w, None).await;
    assert_eq!(c.get("/api/meta").await["rooms_from"]["kind"], "database");
    assert_eq!(c.get("/api/maps").await[0]["rooms"], 3);
    let shop = c.get("/api/rooms/1/1").await;
    assert_eq!(shop["shop"]["name"], "Sword Shop");
    assert_eq!(shop["exits"][0]["dir"], "north");
    assert_eq!(shop["exits"][0]["to"]["name"], "Mercenary Camp");
    assert_eq!(shop["description"][0], "A room.");
    let camp = c.get("/api/rooms/1/2").await;
    assert_eq!(camp["lair"]["monsters"][0]["name"], "mercenary");
    assert_eq!(camp["linked_from"][0]["room"]["room"], 1);
}

#[tokio::test]
async fn rooms_from_a_set_hide_the_mods() {
    let w = armoury().await;
    let dir = tempfile::tempdir().unwrap();
    let room = |m: i64, r: i64, name: &str, lair: &str, n: &str, e: &str| {
        json!({"Map Number": m, "Room Number": r, "Name": name, "Light": 0, "Shop": 0,
               "NPC": 0, "CMD": 0, "Spell": 0, "Lair": lair, "Delay": 5, "Placed": "64,\u{0}",
               "N": n, "S": "0", "E": e, "W": "0", "NE": "0", "NW": "0", "SE": "0",
               "SW": "0", "U": "0", "D": "0"})
    };
    let rooms = json!([
        room(1, 1, "Helfgrim's Blades", "\u{0}", "1/2", "0"),
        room(
            1,
            2,
            "Mercenary Camp",
            "(Max 2): 20,[1-1-5-2]",
            "0",
            "9/9 (Door)"
        ),
        room(1, 3, "Quiet Lane", "\u{0}", "0", "0"),
        room(9, 9, "A Mod's Meadow", "\u{0}", "0", "0"),
    ]);
    std::fs::write(dir.path().join("Rooms.json"), rooms.to_string()).unwrap();
    std::fs::write(
        dir.path().join("Lairs.json"),
        json!([{"GroupIndex": "1-1-5", "AvgExp": 150}]).to_string(),
    )
    .unwrap();
    std::fs::write(
        dir.path().join("Info.json"),
        json!([{"Custom": "test set"}]).to_string(),
    )
    .unwrap();
    let c = Client::new(&w, Some(dir.path().to_path_buf())).await;
    let meta = c.get("/api/meta").await;
    assert_eq!(meta["rooms_from"]["kind"], "set");
    assert_eq!(meta["counts"]["rooms"], 3);
    assert_eq!(c.status("/api/rooms/9/9").await, StatusCode::NOT_FOUND);
    let camp = c.get("/api/rooms/1/2").await;
    assert_eq!(
        camp["exits"],
        json!([]),
        "the exit to the mod's room is hidden"
    );
    assert_eq!(camp["lair"]["group"]["AvgExp"], 150);
    assert_eq!(camp["lair"]["monsters"][0]["name"], "mercenary");
    assert_eq!(camp["description"][0], "A room.");
    let item = c.get("/api/items/64").await;
    assert_eq!(item["where"]["placed"].as_array().unwrap().len(), 3);
    let map = c.get("/api/map/1/2").await;
    assert!(
        map["rooms"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["map"] == 1),
        "the mod's room isn't on the map"
    );
    assert_eq!(map["links"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn shops_list_by_zone_with_what_they_sell_and_buy() {
    let w = armoury().await;
    // the sword shop also buys daggers, with no room on the shelf for them; a gang shop
    w.insert(
        "items",
        &[
            ("number", V::I(70)),
            ("name", V::T("dagger")),
            ("item_type", V::I(1)),
            ("cost", V::I(10)),
            ("currency", V::I(0)),
        ],
    )
    .await;
    w.insert(
        "shop_items",
        &[
            ("shop", V::I(5)),
            ("slot", V::I(1)),
            ("item", V::I(70)),
            ("maxqty", V::I(0)),
        ],
    )
    .await;
    w.insert(
        "shops",
        &[
            ("number", V::I(9)),
            ("name", V::T("Gang Stall")),
            ("shop_type", V::I(11)),
        ],
    )
    .await;
    let c = Client::new(&w, None).await;
    let list = c.get("/api/shops").await;
    let list = list.as_array().unwrap();
    assert_eq!(list.len(), 1, "gang shops aren't listed");
    assert_eq!(list[0]["name"], "Sword Shop");
    assert_eq!(list[0]["maps"], "1");
    assert_eq!(
        (list[0]["sells"].clone(), list[0]["buys"].clone()),
        (json!(1), json!(2))
    );
    assert_eq!(c.get("/api/shops?map=1").await.as_array().unwrap().len(), 1);
    assert!(
        c.get("/api/shops?map=2")
            .await
            .as_array()
            .unwrap()
            .is_empty()
    );
    let shop = c.get("/api/shops/5").await;
    assert_eq!(shop["rooms"][0]["name"], "Helfgrim's Blades");
    assert_eq!(shop["sells"].as_array().unwrap().len(), 1);
    assert_eq!(shop["sells"][0]["item"]["name"], "longsword");
    assert_eq!(shop["sells"][0]["stock"], 29);
    assert_eq!(shop["sells"][0]["restock"], "never restocks");
    let buys = shop["buys"].as_array().unwrap();
    assert_eq!(buys.len(), 2);
    assert_eq!(buys[1]["item"]["name"], "dagger");
    assert_eq!(buys[1]["only_buys"], true);
    assert_eq!(c.get("/api/shops/9").await["gang"], true);
    assert_eq!(c.status("/api/shops/404").await, StatusCode::NOT_FOUND);
    assert_eq!(c.get("/api/meta").await["counts"]["shops"], 1);
}

/// Made-up help topics and social actions (not the game's text).
async fn add_help(w: &World) {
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
    let id = w.int("SELECT id FROM actions WHERE name = 'bow'").await;
    for (slot, text) in [
        (0, "You bow deeply."),
        (2, "You bow to %s."),
        (3, "\x1b[1;33m%s bows to you.\x1b[0m"),
    ] {
        w.insert(
            "action_texts",
            &[
                ("action_id", V::I(id)),
                ("slot", V::I(slot)),
                ("text", V::T(text)),
            ],
        )
        .await;
    }
}

#[tokio::test]
async fn help_lists_topics_by_words_then_text_and_shows_colour_as_spans() {
    let w = armoury().await;
    add_help(&w).await;
    let c = Client::new(&w, None).await;
    let all = c.get("/api/help").await;
    let all = all.as_array().unwrap();
    assert_eq!(all.len(), 2, "the end mark isn't a topic");
    assert_eq!(all[0]["name"], "Rest Sleep");
    assert_eq!(c.get("/api/meta").await["counts"]["help"], 2);

    // the words first, then the text
    let hits = c.get("/api/help?q=rest").await;
    assert_eq!(hits[0]["name"], "Rest Sleep");
    assert_eq!(hits[0]["match"], "topic");
    assert_eq!(hits[1]["name"], "Torches");
    assert_eq!(hits[1]["match"], "text");
    assert_eq!(hits[1]["hint"], "A lit torch shows the way. Rest by one.");
    assert_eq!(c.get("/api/help?q=zzz").await, json!([]));

    let id = hits[0]["id"].as_i64().unwrap();
    let topic = c.get(&format!("/api/help/{id}")).await;
    assert_eq!(topic["name"], "Rest Sleep");
    let lines = topic["text"].as_array().unwrap();
    assert_eq!(lines.len(), 3, "\r\n is one line break");
    assert_eq!(
        lines[1][0],
        json!({"t": "Careful:", "fg": 1, "bg": 0, "b": true})
    );
    assert_eq!(lines[2][0]["t"], "Use .rest.");
    let json = topic["text"].to_string();
    assert!(
        !json.contains('\u{1b}') && !json.contains("[1;31m"),
        "no raw escapes"
    );
    let end = hits.as_array().unwrap().len();
    assert_eq!(end, 2);
    let end_id = w
        .int("SELECT id FROM help_topics WHERE words = 'Help ?'")
        .await;
    assert_eq!(
        c.status(&format!("/api/help/{end_id}")).await,
        StatusCode::NOT_FOUND
    );
    assert_eq!(c.status("/api/help/404").await, StatusCode::NOT_FOUND);
    assert_eq!(c.status("/api/help/x").await, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn social_actions_are_a_section_of_help() {
    let w = armoury().await;
    add_help(&w).await;
    let c = Client::new(&w, None).await;
    let list = c.get("/api/help?section=socials").await;
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert_eq!(list[0]["name"], "bow");
    assert_eq!(list[0]["hint"], "nobody, a player");
    let by_text = c.get("/api/help?section=socials&q=deeply").await;
    assert_eq!(by_text[0]["match"], "text");
    let id = list[0]["id"].as_str().unwrap().to_string();
    let bow = c.get(&format!("/api/help/{id}")).await;
    assert_eq!(bow["kind"], "social");
    assert_eq!(bow["targets"], json!(["nobody", "a player"]));
    let texts = bow["texts"].as_array().unwrap();
    assert_eq!(texts.len(), 3);
    assert_eq!(texts[2]["who"], "On a player: the target sees");
    assert_eq!(texts[2]["text"][0][0]["fg"], 3);
    assert_eq!(c.status("/api/help/s404").await, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn search_finds_help_topics_and_socials() {
    let w = armoury().await;
    add_help(&w).await;
    let c = Client::new(&w, None).await;
    let hits = c.get("/api/search?q=rest").await;
    let hit = hits
        .as_array()
        .unwrap()
        .iter()
        .find(|h| h["kind"] == "help")
        .unwrap();
    assert_eq!(hit["link"]["t"], "help");
    assert_eq!(hit["link"]["name"], "Rest Sleep");
    let bow = c.get("/api/search?q=bo").await;
    assert!(
        bow.as_array()
            .unwrap()
            .iter()
            .any(|h| h["link"]["t"] == "social"
                && h["link"]["id"].as_str().is_some_and(|i| i.starts_with('s')))
    );
}

#[tokio::test]
async fn characters_list_and_show_their_sheet_gear_and_ties() {
    use silvermere_rules::progression::{big_exp_total, new_calc_exp_needed};
    let w = armoury().await;
    w.insert(
        "classes",
        &[
            ("number", V::I(1)),
            ("name", V::T("Mage")),
            ("exp", V::I(20)),
            ("magery", V::I(5)),
        ],
    )
    .await;
    w.insert(
        "races",
        &[
            ("number", V::I(2)),
            ("name", V::T("Elf")),
            ("exp", V::I(10)),
        ],
    )
    .await;
    w.insert(
        "gangs",
        &[
            ("key", V::T("NIGHT OWLS")),
            ("name", V::T("Night Owls")),
            ("leader", V::T("Bram Stone")),
        ],
    )
    .await;
    let gang = w.int("SELECT id FROM gangs WHERE key = 'NIGHT OWLS'").await;
    let bram = w
        .character(
            "Bram",
            "Stone",
            &[
                ("level", V::I(4)),
                ("class", V::I(1)),
                ("race", V::I(2)),
                ("exprem", V::I(1234)),
                ("expbil", V::I(1)),
                ("gang", V::T("night owls")),
                ("evil", V::I(-100)),
                ("hairlen", V::I(1)),
                ("haircol", V::I(6)),
                ("eyecol", V::I(3)),
                ("map", V::I(1)),
                ("room", V::I(1)),
                ("weapon", V::I(64)),
                ("maxmana", V::I(9)),
                ("mana", V::I(5)),
                ("gold", V::I(2)),
                ("lastdate", V::I(1_700_000_000)),
                ("suicpw", V::T("hunter2-too")),
            ],
        )
        .await;
    let account = w
        .int(&format!(
            "SELECT account_id FROM characters WHERE id = {bram}"
        ))
        .await;
    for (table, cols) in [
        (
            "character_inventory",
            vec![("slot", V::I(0)), ("item", V::I(64)), ("uses", V::I(3))],
        ),
        (
            "character_worn",
            vec![("slot", V::I(2)), ("item", V::I(64)), ("uses", V::I(0))],
        ),
        (
            "character_trail",
            vec![("slot", V::I(0)), ("map", V::I(1)), ("room", V::I(2))],
        ),
    ] {
        let mut all = vec![("character_id", V::I(bram))];
        all.extend(cols);
        w.insert(table, &all).await;
    }
    w.insert(
        "bank_books",
        &[
            ("account_id", V::I(account)),
            ("userid", V::T("bram")),
            ("bank", V::I(5)),
            ("balance", V::I(25_000)),
            ("loan", V::I(0)),
        ],
    )
    .await;
    w.insert(
        "character_descriptions",
        &[
            ("account_id", V::I(account)),
            ("text", V::T("Tall and \u{1b}[31mred\u{1b}[0m.")),
            ("approved", V::B(true)),
            ("updated", V::I(5)),
        ],
    )
    .await;
    let c = Client::new(&w, None).await;

    let list = c.get("/api/characters").await;
    assert_eq!(list.as_array().unwrap().len(), 2);
    let row = &c.get("/api/characters?q=bram").await[0];
    assert_eq!(row["name"], "Bram Stone");
    assert_eq!(row["class"]["name"], "Mage");
    assert_eq!(row["race"]["name"], "Elf");
    assert_eq!(row["exp"], 1_000_001_234u64);
    assert_eq!(row["room"]["name"], "Helfgrim's Blades");
    assert_eq!(row["gang"]["id"], gang, "the gang links by its id");
    assert_eq!(row["last_on"], 1_700_000_000);
    assert_eq!(
        c.get("/api/characters?race=2")
            .await
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert!(
        c.get("/api/characters?class=9")
            .await
            .as_array()
            .unwrap()
            .is_empty()
    );

    let v = c.get(&format!("/api/characters/{bram}")).await;
    assert_eq!(v["name"], "Bram Stone");
    assert_eq!(
        v["sheet"]["mana_label"], "Kai",
        "a Kai class has kai, not mana"
    );
    let have = 1_000_001_234u64;
    let need = big_exp_total(new_calc_exp_needed(4, 30));
    assert_eq!(v["progress"]["exp_to_next"], need.saturating_sub(have));
    assert_eq!(v["social"]["alignment"], "Good");
    assert_eq!(v["social"]["hair"], "short blonde hair");
    assert_eq!(v["social"]["eyes"], "pale-blue eyes");
    assert_eq!(v["social"]["gang"]["name"], "Night Owls");
    assert_eq!(v["equipment"]["weapon"]["name"], "longsword");
    assert_eq!(v["equipment"]["worn"][0]["slot"], "Head");
    assert_eq!(v["equipment"]["worn"][0]["item"]["name"], "longsword");
    assert_eq!(v["equipment"]["inventory"][0]["uses"], 3);
    assert_eq!(v["money"]["banks"][0]["bank"]["name"], "Sword Shop");
    assert_eq!(v["location"]["room"]["name"], "Helfgrim's Blades");
    assert_eq!(v["location"]["trail"][0]["name"], "Mercenary Camp");
    // the description's colour code is drawn as a styled run, not shown as an escape
    let line = &v["social"]["description"]["text"][0];
    assert_eq!(line[1]["t"], "red");
    assert_eq!(line[1]["fg"], 1);
    assert!(!v.to_string().contains("\\u001b"));
    assert!(v["raw"].get("suicpw").is_none(), "no suicide password");
    assert_eq!(
        c.status("/api/characters/9999").await,
        StatusCode::NOT_FOUND
    );
    assert_eq!(c.get("/api/meta").await["counts"]["characters"], 2);
    let hits = c.get("/api/search?q=bram").await;
    assert_eq!(hits[0]["kind"], "character");
    assert_eq!(hits[0]["link"]["id"], bram);
}

#[tokio::test]
async fn a_room_shows_what_guards_its_exits_and_what_it_makes() {
    let w = armoury().await;
    // a guard post: random mercenaries; east a door, south a trap, west a hidden way, up the
    // camp
    w.insert(
        "rooms",
        &[
            ("map", V::I(1)),
            ("room", V::I(4)),
            ("name", V::T("Guard Post")),
            ("genmonster", V::I(20)),
        ],
    )
    .await;
    let post = w
        .int("SELECT id FROM rooms WHERE map = 1 AND room = 4")
        .await;
    for (slot, target, ty, par1, par2) in [
        (2, 1, 7, 2, -20), // Door, locked, bonus -20
        (1, 2, 9, 30, 0),  // Trap, 30 damage, armed
        (3, 3, 6, 2, -2),  // Hidden, needs searching, 2 blocks in any order
        (8, 2, 0, 0, 0),   // up
    ] {
        w.insert(
            "room_exits",
            &[
                ("room_id", V::I(post)),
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
    let c = Client::new(&w, None).await;
    let room = c.get("/api/rooms/1/4").await;
    let exit = |dir: &str| {
        room["exits"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["dir"] == dir)
            .unwrap()["rules"]
            .clone()
    };
    let door = exit("east");
    assert_eq!(door["group"], "lock");
    assert_eq!(door["state"], "locked");
    assert_eq!(door["rules"][0], "Pick the lock: d100 under Picklocks − 20");
    assert_eq!(door["rules"][1], "Bash: d100 under Strength − 20");
    let trap = exit("south");
    assert_eq!(trap["group"], "trap");
    assert_eq!(trap["state"], "armed");
    assert_eq!(trap["rules"][0], "Springs for 15–30 damage");
    let hidden = exit("west");
    assert_eq!(hidden["group"], "hidden");
    assert_eq!(
        hidden["rules"][1],
        "Blocked: 2 actions to open, in any order"
    );
    assert!(exit("up").is_null(), "a plain exit has no rules");
    assert_eq!(room["spawns"]["how"], "random");
    assert_eq!(room["spawns"]["monsters"][0]["name"], "mercenary");
    assert!(
        c.get("/api/rooms/1/3").await["spawns"].is_null(),
        "a room with no spawn fields makes nothing"
    );
    // on the map, up leaves the floor
    let map = c.get("/api/map/1/4").await;
    let here = map["rooms"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["room"] == 4)
        .unwrap()
        .clone();
    let off = here["off"].as_array().unwrap();
    assert_eq!(off.len(), 1);
    assert_eq!(
        (
            off[0]["dir"].clone(),
            off[0]["room"].clone(),
            off[0]["name"].clone()
        ),
        (json!("up"), json!(2), json!("Mercenary Camp"))
    );
}

#[tokio::test]
async fn the_map_lays_rooms_out_north_up() {
    let w = armoury().await;
    let c = Client::new(&w, None).await;
    let map = c.get("/api/map/1/1").await;
    assert_eq!(map["focus"], json!({"map": 1, "room": 1}));
    let rooms = map["rooms"].as_array().unwrap();
    assert_eq!(rooms.len(), 2, "the shop and the camp north of it");
    let at = |n: i64| {
        let r = rooms.iter().find(|r| r["room"] == n).unwrap();
        (r["x"].as_i64().unwrap(), r["y"].as_i64().unwrap())
    };
    let (shop, camp) = (at(1), at(2));
    assert_eq!((camp.0, camp.1), (shop.0, shop.1 - 1), "north is up");
    assert_eq!(rooms.iter().find(|r| r["room"] == 2).unwrap()["lair"], true);
    let shop_of = |n: i64| rooms.iter().find(|r| r["room"] == n).unwrap()["shop"].clone();
    assert_eq!(
        (shop_of(1), shop_of(2)),
        (json!(5), json!(0)),
        "the shop's number, for its links"
    );
    let link = &map["links"][0];
    assert_eq!(link["kind"], "adjacent");
    assert_eq!(link["one_way"], true, "the camp has no way back");
    // the camp's map is the same layout, picked on the camp
    let camp = c.get("/api/map/1/2").await;
    assert_eq!(camp["origin"], map["origin"]);
    assert_eq!(camp["focus"]["room"], 2);
    // a room with no exits is a map of its own
    assert_eq!(
        c.get("/api/map/1/3").await["rooms"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    // a map by number: around its best-connected room
    assert_eq!(c.get("/api/map/1").await["focus"]["room"], 1);
    assert_eq!(c.status("/api/map/1/99").await, StatusCode::NOT_FOUND);
    assert_eq!(c.status("/api/map/7").await, StatusCode::NOT_FOUND);
    let (status, js) = c
        .call(Request::get("/d3.min.js").body(Body::empty()).unwrap())
        .await;
    assert_eq!(status, StatusCode::OK);
    assert!(js.contains("d3js.org v7"));
    let (status, icon) = c
        .call(Request::get("/favicon.svg").body(Body::empty()).unwrap())
        .await;
    assert_eq!(status, StatusCode::OK);
    assert!(icon.starts_with("<svg"));
}

#[tokio::test]
async fn an_unreadable_set_falls_back_to_the_database() {
    let w = armoury().await;
    let c = Client::new(&w, Some("no/such/set".into())).await;
    let meta = c.get("/api/meta").await;
    assert_eq!(meta["rooms_from"]["kind"], "database");
    assert!(meta["rooms_from"]["set_error"].is_string());
    assert_eq!(meta["counts"]["rooms"], 3);
}

#[tokio::test]
async fn search_finds_things_and_places() {
    let w = armoury().await;
    let c = Client::new(&w, None).await;
    let hits = c.get("/api/search?q=merc").await;
    let kinds: Vec<&str> = hits
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["monster", "room"]);
    assert_eq!(
        c.get("/api/search?q=1/3").await[0]["link"]["name"],
        "Quiet Lane"
    );
}

#[tokio::test]
async fn missing_things_are_404_and_the_page_is_served() {
    let w = armoury().await;
    let c = Client::new(&w, None).await;
    for p in [
        "/api/items/9",
        "/api/monsters/9",
        "/api/rooms/1/99",
        "/api/maps/7/rooms",
        "/nope",
    ] {
        assert_eq!(c.status(p).await, StatusCode::NOT_FOUND, "{p}");
    }
    let (status, html) = c.call(Request::get("/").body(Body::empty()).unwrap()).await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("/app.js"));
    assert_eq!(c.status("/app.js").await, StatusCode::OK);
}

#[tokio::test]
async fn reload_reads_the_world_again() {
    let w = armoury().await;
    let c = Client::new(&w, None).await;
    w.insert(
        "items",
        &[("number", V::I(65)), ("name", V::T("broadsword"))],
    )
    .await;
    assert_eq!(c.status("/api/items/65").await, StatusCode::NOT_FOUND);
    let (status, _) = c
        .call(Request::post("/api/reload").body(Body::empty()).unwrap())
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(c.get("/api/items/65").await["name"], "broadsword");
}

/// Closing the page drops its request. On Windows a build dropped halfway kept its file open,
/// and the next Reload couldn't remove it.
#[tokio::test]
async fn a_reload_nobody_waits_for_doesnt_break_the_next() {
    let w = armoury().await;
    let c = Client::new(&w, None).await;
    let reload = || c.call(Request::post("/api/reload").body(Body::empty()).unwrap());
    for ms in [5, 10, 20, 30, 40, 60] {
        let gone = tokio::time::timeout(std::time::Duration::from_millis(ms), reload()).await;
        let (status, body) = reload().await;
        assert_eq!(
            status,
            StatusCode::OK,
            "after {ms} ms, {}: {body}",
            gone.is_err()
        );
    }
}

#[tokio::test]
async fn classes_and_races() {
    let w = armoury().await;
    w.insert(
        "classes",
        &[
            ("number", V::I(12)),
            ("name", V::T("Mage")),
            ("basehp", V::I(3)),
            ("hplevel", V::I(3)),
            ("exp", V::I(40)),
            ("magery", V::I(1)),
            ("magelvl", V::I(2)),
            ("weapon", V::I(9)),
            ("armour", V::I(1)),
            ("titles", V::I(3012)),
        ],
    )
    .await;
    w.insert(
        "text_blocks",
        &[
            ("number", V::I(3012)),
            ("part", V::I(0)),
            (
                "text",
                V::T("Apprentice\r\nConjurer|Conjuress\r\nConjurer|Conjuress\r\n"),
            ),
        ],
    )
    .await;
    for (n, name, magery, magelvl) in [
        (1, "magic missile", 1, 1),
        (4, "burning summon", 1, 0),
        (2, "fireball", 1, 3),
        (3, "minor healing", 2, 1),
    ] {
        w.insert(
            "spells",
            &[
                ("number", V::I(n)),
                ("name", V::T(name)),
                ("magery", V::I(magery)),
                ("magelvl", V::I(magelvl)),
                ("level", V::I(if n == 4 { 0 } else { 1 })),
            ],
        )
        .await;
    }
    w.insert(
        "shops",
        &[
            ("number", V::I(22)),
            ("name", V::T("Mage Training Room")),
            ("shop_type", V::I(8)),
            ("trainclass", V::I(12)),
            ("minlevel", V::I(1)),
            ("maxlevel", V::I(10)),
        ],
    )
    .await;
    w.insert(
        "item_classes",
        &[("item", V::I(64)), ("slot", V::I(0)), ("class", V::I(12))],
    )
    .await;
    w.insert(
        "races",
        &[
            ("number", V::I(1)),
            ("name", V::T("Human")),
            ("exp", V::I(25)),
            ("basecp", V::I(100)),
            ("minstr", V::I(40)),
            ("maxstr", V::I(100)),
        ],
    )
    .await;
    w.insert(
        "race_abilities",
        &[
            ("race", V::I(1)),
            ("slot", V::I(0)),
            ("ability", V::I(1)),
            ("value", V::I(5)),
        ],
    )
    .await;
    let c = Client::new(&w, None).await;
    assert_eq!(c.get("/api/meta").await["counts"]["classes"], 1);
    let list = c.get("/api/classes").await;
    assert_eq!(list[0]["magic"], "Mage 2");
    let mage = c.get("/api/classes/12").await;
    assert_eq!(mage["weapons"], "Limited");
    // its school up to its magery level: not fireball (3), not the priest's spell, not the
    // level-0 monster spell
    let spells: Vec<&str> = mage["spells"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["spell"]["name"].as_str().unwrap())
        .collect();
    assert_eq!(spells, ["magic missile"]);
    assert_eq!(
        mage["titles"][1],
        json!({"from": 2, "to": 3, "male": "Conjurer", "female": "Conjuress"})
    );
    assert_eq!(mage["trainers"][0]["shop"]["name"], "Mage Training Room");
    assert_eq!(mage["items"][0]["name"], "longsword");
    assert_eq!(c.get("/api/items/64").await["classes"][0]["t"], "class");

    // the experience table: the class's +40 and the race's +25 make the +65 whose levels
    // the engine's tests work out by hand
    assert_eq!(mage["races"][0]["name"], "Human");
    assert_eq!(mage["races"][0]["exp"], 25);
    let exp = c.get("/api/classes/12/exp?race=1").await;
    assert_eq!(
        (&exp["class_exp"], &exp["race_exp"], &exp["modifier"]),
        (&json!(40), &json!(25), &json!(65))
    );
    assert_eq!(exp["race"]["name"], "Human");
    let levels = exp["levels"].as_array().unwrap();
    assert_eq!(levels.len(), 50);
    assert_eq!(levels[0], json!({"level": 1, "total": 0, "step": 0}));
    assert_eq!(levels[2], json!({"level": 3, "total": 3300, "step": 1650}));
    assert_eq!(levels[49]["total"], 445_812_100);
    for path in [
        "/api/classes/9/exp?race=1",
        "/api/classes/12/exp?race=9",
        "/api/classes/12/exp?race=x",
        "/api/classes/12/exp",
    ] {
        assert_eq!(c.status(path).await, StatusCode::NOT_FOUND, "{path}");
    }

    let human = c.get("/api/races/1").await;
    assert_eq!(human["cp"], 100);
    assert_eq!(
        human["stats"][0],
        json!({"stat": "Strength", "min": 40, "max": 100})
    );
    assert_eq!(human["abilities"].as_array().unwrap().len(), 1);
    assert_eq!(c.status("/api/races/9").await, StatusCode::NOT_FOUND);
    assert_eq!(c.get("/api/search?q=human").await[0]["kind"], "race");
}

#[tokio::test]
async fn classes_and_races_show_their_help_screens() {
    let w = armoury().await;
    w.insert("classes", &[("number", V::I(12)), ("name", V::T("Mage"))])
        .await;
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("WCCMMHLP.MSG"),
        "HL1B0 {Overview} T Help Body\r\n\r\n\
         HL1T25 {Mages} S 30 Help Topic String\r\n\r\n\
         HL1B25 {\x1b[0;1;33mMAGES\x1b[3C\x1b[0m100%% %c} T Help Body\r\n\r\n\
         HL1T44 {Gaunts Gaunt Ones} S 30 Help Topic String\r\n\r\n\
         HL1B44 {grey} T Help Body\r\n\r\n\
         HL1T9999 {Help ?} S 30 Help Topic String\r\n\r\n\
         HL1B9999 {end} T Help Body\r\n",
    )
    .unwrap();
    let c = Client::with(&w, None, Some(dir.path().to_path_buf())).await;
    // the Help tab counts the `help_topics` table, which this world leaves empty
    assert_eq!(c.get("/api/meta").await["counts"]["help"], 0);
    let help = &c.get("/api/classes/12").await["help"];
    assert_eq!(
        help,
        &json!([[
            {"t": "MAGES", "fg": 3, "bg": 0, "b": true},
            {"t": "   100% .", "fg": 7, "bg": 0, "b": false},
        ]])
    );
    w.insert(
        "races",
        &[("number", V::I(14)), ("name", V::T("Gaunt One"))],
    )
    .await;
    let c = Client::with(&w, None, Some(dir.path().to_path_buf())).await;
    assert_eq!(c.get("/api/races/14").await["help"][0][0]["t"], "grey");
    // a class with no topic of its own has none, and a missing folder is no failure
    let c = Client::with(&w, None, Some(dir.path().join("nowhere"))).await;
    assert_eq!(c.get("/api/classes/12").await["help"], Value::Null);
}

#[tokio::test]
async fn items_by_minimum_level() {
    let w = armoury().await;
    // ABL_MINLEVEL (135): level 5 and up
    w.insert(
        "item_abilities",
        &[
            ("item", V::I(64)),
            ("slot", V::I(0)),
            ("ability", V::I(135)),
            ("value", V::I(5)),
        ],
    )
    .await;
    let c = Client::new(&w, None).await;
    let list = c.get("/api/items?q=longsword").await;
    assert_eq!(
        (list[0]["lvl"].clone(), list[0]["lvl_text"].clone()),
        (json!(5), json!("5"))
    );
    let ids = |v: Value| {
        v.as_array()
            .unwrap()
            .iter()
            .map(|r| r["id"].as_i64().unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(c.get("/api/items?lvmin=5&lvmax=5").await), [64]);
    assert!(!ids(c.get("/api/items?lvmax=4").await).contains(&64));
    assert_eq!(ids(c.get("/api/items?lvmin=6").await), Vec::<i64>::new());
    // nonsense is no filter
    assert!(ids(c.get("/api/items?lvmin=x").await).contains(&64));
}

#[tokio::test]
async fn spells_and_who_uses_them() {
    let w = armoury().await;
    // magic missile: Mage 1, level 1, 4-12 plus 1 max every 2 levels, counted to level 6
    w.insert(
        "spells",
        &[
            ("number", V::I(1)),
            ("name", V::T("magic missile")),
            ("shortnm", V::T("mmis")),
            ("magery", V::I(1)),
            ("magelvl", V::I(1)),
            ("level", V::I(1)),
            ("minval", V::I(4)),
            ("maxval", V::I(12)),
            ("maxinc", V::I(1)),
            ("maxlvls", V::I(2)),
            ("levelcap", V::I(6)),
            ("resmode", V::I(2)),
            ("resstat", V::I(0)),
        ],
    )
    .await;
    // a monster's spell: never learned
    w.insert(
        "spells",
        &[
            ("number", V::I(2)),
            ("name", V::T("burning summon")),
            ("magery", V::I(1)),
            ("level", V::I(0)),
        ],
    )
    .await;
    // built but never put in the game
    w.insert(
        "spells",
        &[
            ("number", V::I(3)),
            ("name", V::T("dusty curse")),
            ("level", V::I(0)),
        ],
    )
    .await;
    w.insert(
        "monster_spells",
        &[
            ("monster", V::I(20)),
            ("slot", V::I(0)),
            ("spell", V::I(2)),
            ("pct", V::I(10)),
            ("level", V::I(3)),
        ],
    )
    .await;
    // the longsword's "One Time Cast" (ability 43) of magic missile
    w.insert(
        "item_abilities",
        &[
            ("item", V::I(64)),
            ("slot", V::I(0)),
            ("ability", V::I(43)),
            ("value", V::I(1)),
        ],
    )
    .await;
    w.insert(
        "classes",
        &[
            ("number", V::I(12)),
            ("name", V::T("Mage")),
            ("magery", V::I(1)),
            ("magelvl", V::I(3)),
        ],
    )
    .await;
    // room 1/4's command block: eating the fungus goes on in block 51, which casts it
    w.insert(
        "text_blocks",
        &[
            ("number", V::I(50)),
            ("part", V::I(0)),
            (
                "text",
                V::T("eat fungus:message 3:text 51\r\nlook:message 4\r\n"),
            ),
        ],
    )
    .await;
    w.insert(
        "text_blocks",
        &[
            ("number", V::I(51)),
            ("part", V::I(0)),
            ("text", V::T("random 52:text 50\r\n")),
        ],
    )
    .await;
    // a random table: the roll, then the clauses
    w.insert(
        "text_blocks",
        &[
            ("number", V::I(52)),
            ("part", V::I(0)),
            ("text", V::T("50:cast 9\r\n100:cast 2\r\n")),
        ],
    )
    .await;
    w.insert(
        "rooms",
        &[
            ("map", V::I(1)),
            ("room", V::I(4)),
            ("name", V::T("Cave Mouth")),
            ("cmdtext", V::I(50)),
        ],
    )
    .await;
    let c = Client::new(&w, None).await;
    assert_eq!(c.get("/api/meta").await["counts"]["spells"], 1);
    // the list: learned spells only, by school, level and name or command
    let names = |v: Value| {
        v.as_array()
            .unwrap()
            .iter()
            .map(|r| r["name"].as_str().unwrap().to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(names(c.get("/api/spells").await), ["magic missile"]);
    assert_eq!(names(c.get("/api/spells?all=1").await).len(), 3);
    // the orphans: no class learns them, nothing uses them
    assert_eq!(
        names(c.get("/api/spells?school=orphan").await),
        ["dusty curse"]
    );
    assert_eq!(c.get("/api/meta").await["counts"]["orphan_spells"], 1);
    assert_eq!(c.get("/api/spells/3").await["orphan"], true);
    assert_eq!(c.get("/api/spells/2").await["orphan"], false);
    assert_eq!(names(c.get("/api/spells?q=mmis").await), ["magic missile"]);
    assert_eq!(names(c.get("/api/spells?school=2").await).len(), 0);
    assert_eq!(names(c.get("/api/spells?lvmin=2").await).len(), 0);

    let mm = c.get("/api/spells/1").await;
    assert_eq!(mm["classes"][0]["name"], "Mage");
    assert_eq!(mm["resist"]["stat"], "Magic Resistance");
    // 12 + level/2, the level held to 6
    let at: Vec<(i64, i64)> = mm["strength"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| (s["level"].as_i64().unwrap(), s["max"].as_i64().unwrap()))
        .collect();
    assert_eq!(at, [(1, 12), (5, 14), (6, 15)]);
    // the abilities naming the spell, and its name from the ability's word
    assert_eq!(mm["used"]["items"][0]["link"]["name"], "longsword");
    assert!(
        mm["used"]["items"][0]["how"]
            .as_str()
            .unwrap()
            .contains("Cast")
    );

    // a level-0 spell still has its page, and the monster that casts it
    let bs = c.get("/api/spells/2").await;
    assert_eq!(bs["learned"], false);
    assert_eq!(bs["classes"], json!([]));
    assert_eq!(bs["used"]["monsters"][0]["monster"]["name"], "mercenary");
    assert_eq!(bs["used"]["rooms"][0]["how"], "\"eat fungus\" casts it");
    assert!(c.get("/api/search?q=burning").await[0]["kind"] == "spell");
    assert_eq!(c.status("/api/spells/99").await, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn orphaned_monsters() {
    let w = armoury().await;
    // the mercenary (20) has the armoury's lair; these others:
    for (n, name, montype, genindex) in [
        (30, "lost wraith", 5, 4), // nothing brings it in
        (31, "imp", 5, 4),         // a spell's Summon Creature
        (32, "rat", 2, 3),         // a Normal room's pool: group 2, levels 1-5
        (33, "stone golem", 5, 9), // a room script's summon
        (34, "big rat", 2, 9),     // group 2 but above the pool's levels
    ] {
        w.insert(
            "monsters",
            &[
                ("number", V::I(n)),
                ("name", V::T(name)),
                ("montype", V::I(montype)),
                ("genindex", V::I(genindex)),
            ],
        )
        .await;
    }
    w.insert(
        "spells",
        &[
            ("number", V::I(7)),
            ("name", V::T("call imp")),
            ("level", V::I(0)),
        ],
    )
    .await;
    w.insert(
        "spell_abilities",
        &[
            ("spell", V::I(7)),
            ("slot", V::I(0)),
            ("ability", V::I(12)),
            ("value", V::I(31)),
        ],
    )
    .await;
    w.insert(
        "text_blocks",
        &[
            ("number", V::I(60)),
            ("part", V::I(0)),
            ("text", V::T("pull lever:summon 33\r\n")),
        ],
    )
    .await;
    w.insert(
        "rooms",
        &[
            ("map", V::I(1)),
            ("room", V::I(5)),
            ("name", V::T("Sewer")),
            ("room_type", V::I(0)),
            ("maxmonsters", V::I(3)),
            ("mongroup", V::I(2)),
            ("minlevel", V::I(1)),
            ("maxlevel", V::I(5)),
            ("cmdtext", V::I(60)),
        ],
    )
    .await;
    let c = Client::new(&w, None).await;
    let ids = |v: Value| {
        v.as_array()
            .unwrap()
            .iter()
            .map(|r| r["id"].as_i64().unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(c.get("/api/monsters?orphan=1").await), [30, 34]);
    assert_eq!(c.get("/api/meta").await["counts"]["orphan_monsters"], 2);
    assert_eq!(c.get("/api/monsters/30").await["orphan"], true);
    assert_eq!(c.get("/api/monsters/20").await["orphan"], false);
    let imp = c.get("/api/monsters/31").await;
    assert_eq!(imp["summoned"][0]["link"]["name"], "call imp");
    let golem = c.get("/api/monsters/33").await;
    assert_eq!(golem["summoned"][0]["how"], "\"pull lever\" summons it");
    assert_eq!(golem["summoned"][0]["link"]["t"], "room");
}

#[tokio::test]
async fn gangs_list_members_flags_and_house() {
    let w = armoury().await;
    // a deed for the Orange house (value 2), held by a gang member; its room
    w.insert(
        "items",
        &[
            ("number", V::I(95)),
            ("name", V::T("orange house deed")),
            ("item_type", V::I(2)),
            ("weight", V::I(1)),
            ("charges", V::I(-1)),
        ],
    )
    .await;
    w.insert(
        "item_abilities",
        &[
            ("item", V::I(95)),
            ("slot", V::I(0)),
            ("ability", V::I(181)),
            ("value", V::I(2)),
        ],
    )
    .await;
    w.insert(
        "rooms",
        &[
            ("map", V::I(1)),
            ("room", V::I(9)),
            ("name", V::T("Orange House")),
            ("ganghouse", V::I(2)),
        ],
    )
    .await;
    for (name, leader, exp, created, members, flags) in [
        ("Iron Wolves", "bram", 125_000, 1_709_942_400, 2, 0),
        ("Lost Ghosts", "Nobody", 40, 0, 0, 0x5),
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
    let mut bram = 0;
    for (first, last, gang) in [
        ("Bram", "Ironside", "iron wolves"),
        ("Wren", "Ashby", "Iron Wolves"),
    ] {
        let id = w
            .character(first, last, &[("gang", V::T(gang)), ("level", V::I(7))])
            .await;
        if first == "Wren" {
            // the deed is in a member's pack, not the leader's
            w.insert(
                "character_inventory",
                &[
                    ("character_id", V::I(id)),
                    ("slot", V::I(0)),
                    ("item", V::I(95)),
                ],
            )
            .await;
        } else {
            bram = id;
        }
    }
    let c = Client::new(&w, None).await;
    assert_eq!(c.get("/api/meta").await["counts"]["gangs"], 2);

    let list = c.get("/api/gangs").await;
    let list = list.as_array().unwrap();
    assert_eq!(list.len(), 2);
    let wolves = &list[0];
    assert_eq!(wolves["name"], "Iron Wolves");
    assert_eq!(wolves["leader"], "bram");
    assert_eq!(wolves["leader_link"]["t"], "character");
    assert_eq!(wolves["leader_link"]["id"], bram);
    assert_eq!(wolves["leader_link"]["name"], "Bram Ironside");
    assert_eq!(wolves["members"], 2);
    assert_eq!(wolves["exp"], 125_000);
    assert_eq!(wolves["founded"], "2024-03-09");
    assert_eq!(list[1]["leader_link"], Value::Null, "no such character");
    assert_eq!(list[1]["founded"], "");
    assert_eq!(
        list[1]["flags"],
        json!(["disbanded", "hidden from the top gangs list"])
    );
    assert_eq!(
        c.get("/api/gangs?q=GHOST").await.as_array().unwrap().len(),
        1
    );
    assert_eq!(
        c.get("/api/gangs?q=bram").await.as_array().unwrap().len(),
        1
    );

    let id = wolves["id"].as_i64().unwrap();
    let g = c.get(&format!("/api/gangs/{id}")).await;
    let members: Vec<&str> = g["members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["character"]["name"].as_str().unwrap())
        .collect();
    assert_eq!(members, ["Bram Ironside", "Wren Ashby"]);
    assert_eq!(g["members"][0]["leader"], true);
    assert_eq!(g["members"][1]["leader"], false);
    assert_eq!(g["members"][1]["level"], 7);
    assert_eq!(g["house"]["name"], "Orange Gang House");
    assert_eq!(g["house"]["rooms"][0]["name"], "Orange House");
    assert_eq!(g["house"]["rooms"][0]["room"], 9);
    assert_eq!(g["flags"], json!([]));
    assert!(g["raw"].is_object());

    let ghosts = c
        .get(&format!("/api/gangs/{}", list[1]["id"].as_i64().unwrap()))
        .await;
    assert_eq!(ghosts["house"], Value::Null);
    assert_eq!(ghosts["members"], json!([]));
    assert_eq!(c.status("/api/gangs/999").await, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn meta_says_when_the_build_was_made_and_what_the_packs_did() {
    let mut w = armoury().await;
    w.scripts_with(&[
        (
            "packs/forge/pack.toml",
            "name = \"forge\"\nversion = \"0.1.0\"\nrequires = \">=1\"\n",
        ),
        (
            "packs/forge/forge.lua",
            "sm.define.help{ words = 'forge', text = 'Hot.' }",
        ),
    ]);
    let c = Client::new(&w, None).await;
    let b = &c.get("/api/meta").await["build"];
    assert!(b["built_at"].as_i64().unwrap() > 0);
    assert_eq!(b["packs"], json!(["forge"]));
    assert_eq!(b["pack_error"], Value::Null);

    w.scripts_with(&[("packs/forge/forge.lua", "this isn't lua")]);
    let c = Client::new(&w, None).await;
    let b = &c.get("/api/meta").await["build"];
    assert!(
        b["pack_error"].as_str().unwrap().contains("forge.lua"),
        "{b}"
    );
}

/// A lair a pack's script fills has nothing in its room's record: `sm.define.lair` says so.
#[tokio::test]
async fn a_lair_a_script_fills_is_a_lair_everywhere() {
    let mut w = armoury().await;
    w.insert("monsters", &[("number", V::I(21)), ("name", V::T("ogre"))])
        .await;
    w.scripts_with(&[
        (
            "packs/den/pack.toml",
            "name = \"den\"\nversion = \"0.1.0\"\nrequires = \">=1\"\n",
        ),
        (
            "packs/den/den.lua",
            // the shop twice over, the camp (a lair already), and a room that isn't there
            "sm.define.lair{ map = 1, room = 1, monsters = { 21 }, max = 1 }
             sm.define.lair{ map = 1, room = 1, monsters = { 20, 21 }, max = 4 }
             sm.define.lair{ map = 1, room = 2, monsters = { 21 }, max = 1 }
             sm.define.lair{ map = 1, room = 99, monsters = { 21 }, max = 1 }",
        ),
    ]);
    let c = Client::new(&w, None).await;
    assert_eq!(c.get("/api/meta").await["build"]["pack_error"], Value::Null);
    let names = |l: &Value| -> Vec<String> {
        let l = l["monsters"].as_array().unwrap();
        l.iter()
            .map(|m| m["name"].as_str().unwrap().to_string())
            .collect()
    };
    let shop = c.get("/api/rooms/1/1").await;
    assert_eq!(names(&shop["lair"]), ["ogre", "mercenary"]);
    assert_eq!(shop["lair"]["max"], 4);
    assert_eq!(shop["lair"]["scripted"], true);
    assert_eq!(shop["spawns"]["how"], "lair");
    assert!(shop["spawns"]["note"].as_str().unwrap().contains("script"));
    // the camp keeps its own group, and gains the script's monster
    let camp = c.get("/api/rooms/1/2").await;
    assert_eq!(names(&camp["lair"]), ["mercenary", "ogre"]);
    assert_eq!(camp["lair"]["scripted"], false);
    // on its monster's page, which is no orphan, and on the map
    let ogre = c.get("/api/monsters/21").await;
    assert_eq!(ogre["lairs"].as_array().unwrap().len(), 2);
    let orphans = c.get("/api/monsters?orphan=1").await;
    assert_eq!(orphans, json!([]));
    let map = c.get("/api/map/1/1").await;
    let on_map = map["rooms"].as_array().unwrap();
    assert!(on_map.iter().find(|r| r["room"] == 1).unwrap()["lair"] == true);
}

/// A spell a pack's script casts for a monster isn't in its record: `sm.define.cast` says so.
#[tokio::test]
async fn a_spell_a_script_casts_is_on_the_monsters_page() {
    let mut w = armoury().await;
    for (n, name) in [(7, "chain lightning"), (8, "call imp")] {
        let cols = [
            ("number", V::I(n)),
            ("name", V::T(name)),
            ("level", V::I(0)),
        ];
        w.insert("spells", &cols).await;
    }
    w.scripts_with(&[
        (
            "packs/fight/pack.toml",
            "name = \"fight\"\nversion = \"0.1.0\"\nrequires = \">=1\"\n",
        ),
        (
            "packs/fight/fight.lua",
            // and one spell that isn't there
            "sm.define.cast{ monster = 20, spell = 7, when = 'every 5 rounds' }
             sm.define.cast{ monster = 20, spell = 99, when = 'never' }",
        ),
    ]);
    let c = Client::new(&w, None).await;
    assert_eq!(c.get("/api/meta").await["build"]["pack_error"], Value::Null);
    let m = c.get("/api/monsters/20").await;
    let casts = m["script_casts"].as_array().unwrap();
    assert_eq!(casts.len(), 1);
    assert_eq!(casts[0]["spell"]["name"], "chain lightning");
    assert_eq!(casts[0]["when"], "every 5 rounds");
    let s = c.get("/api/spells/7").await;
    assert_eq!(s["orphan"], false);
    assert_eq!(s["used"]["monsters"][0]["monster"]["name"], "mercenary");
    let how = s["used"]["monsters"][0]["how"].as_str().unwrap();
    assert!(how.contains("script: every 5 rounds"), "{how}");
    assert_eq!(c.get("/api/spells/8").await["orphan"], true);
}

/// Maps go by their commonest room name, unless a pack names them.
#[tokio::test]
async fn a_pack_names_its_map() {
    let mut w = armoury().await;
    let c = Client::new(&w, None).await;
    assert_eq!(c.get("/api/maps").await[0]["name"], Value::Null);
    w.scripts_with(&[
        (
            "packs/town/pack.toml",
            "name = \"town\"\nversion = \"0.1.0\"\nrequires = \">=1\"\n",
        ),
        (
            "packs/town/town.lua",
            "sm.define.map{ map = 1, name = 'The Town' }",
        ),
    ]);
    let c = Client::new(&w, None).await;
    assert_eq!(c.get("/api/maps").await[0]["name"], "The Town");
}
