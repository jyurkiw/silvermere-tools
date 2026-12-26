//! Changing a character: from the page (`/api/edit`, with `smt serve --edit`), and the lock
//! every change is made under.

mod common;
use common::{V, World, world};

use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use serde_json::{Value, json};
use silvermere_db::{Write, WriterGuard};
use silvermere_tools::edit::REWRITTEN;
use silvermere_tools::web::{App, router};
use tower::ServiceExt;

/// Ysolde, with 12 gold, two bank books and a two-key ring; a sword, a key, a limited ring.
async fn town() -> (World, i64) {
    let w = world().await;
    for (n, name, ty, weight, charges, limit) in [
        (10, "broadsword", 1, 30, -1, 0),
        (11, "brass key", 7, 1, 3, 0),
        (12, "ring of life", 0, 2, 0, 1),
    ] {
        w.insert(
            "items",
            &[
                ("number", V::I(n)),
                ("name", V::T(name)),
                ("item_type", V::I(ty)),
                ("weight", V::I(weight)),
                ("charges", V::I(charges)),
                ("limit_copies", V::I(limit)),
            ],
        )
        .await;
    }
    w.insert(
        "shops",
        &[("number", V::I(8)), ("name", V::T("Bank of Silvermere"))],
    )
    .await;
    let id = w
        .character(
            "Ysolde",
            "Varr",
            &[
                ("gold", V::I(12)),
                ("nkeyslots", V::I(2)),
                ("wgt", V::I(100)),
            ],
        )
        .await;
    let account = w
        .int(&format!(
            "SELECT account_id FROM characters WHERE id = {id}"
        ))
        .await;
    for (bank, balance, loan) in [(8, 5000, 0), (9, 70, 40)] {
        w.insert(
            "bank_books",
            &[
                ("account_id", V::I(account)),
                ("userid", V::T("ysolde")),
                ("bank", V::I(bank)),
                ("balance", V::I(balance)),
                ("loan", V::I(loan)),
            ],
        )
        .await;
    }
    (w, id)
}

struct Page(axum::Router);

impl Page {
    async fn new(w: &World, edit: bool) -> Self {
        let target = w.web_target();
        silvermere_tools::webdb::build("test", &target, w.scripts.as_deref())
            .await
            .unwrap();
        let live = edit.then(|| w.db.url().to_string());
        let app = App::new(
            target,
            w.scripts.clone(),
            "test".into(),
            None,
            None,
            None,
            live,
        )
        .await
        .unwrap();
        Page(router(app))
    }

    async fn call(&self, req: Request<Body>) -> (StatusCode, Value) {
        let res = self.0.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let body = to_bytes(res.into_body(), usize::MAX).await.unwrap();
        let v = serde_json::from_slice(&body)
            .unwrap_or_else(|_| json!(String::from_utf8_lossy(&body).to_string()));
        (status, v)
    }

    async fn get(&self, path: &str) -> (StatusCode, Value) {
        self.call(Request::get(path).body(Body::empty()).unwrap())
            .await
    }

    async fn post(&self, path: &str, body: &Value, origin: Option<&str>) -> (StatusCode, Value) {
        let mut r = Request::post(path)
            .header("host", "localhost:8470")
            .header("content-type", "application/json");
        if let Some(o) = origin {
            r = r.header("origin", o);
        }
        self.call(r.body(Body::from(body.to_string())).unwrap())
            .await
    }

    /// A change the page itself sends.
    async fn change(&self, path: &str, body: &Value) -> (StatusCode, Value) {
        self.post(path, body, Some("http://localhost:8470")).await
    }
}

/// The body that sets Ysolde's gold and her first balance from what they are at the start.
fn richer(gold: i64, balance: i64) -> Value {
    let money = |gold, balance| {
        json!({"coins": {"copper": 0, "silver": 0, "gold": gold, "platinum": 0, "runic": 0},
               "books": [{"bank": 8, "balance": balance}, {"bank": 9, "balance": 70}]})
    };
    json!({"was": money(12, 5000), "now": money(gold, balance)})
}

async fn gold(w: &World, id: i64) -> i64 {
    w.int(&format!("SELECT gold FROM characters WHERE id = {id}"))
        .await
}

#[tokio::test]
async fn coins_and_balances_are_set() {
    let (w, id) = town().await;
    let p = Page::new(&w, true).await;
    assert_eq!(p.get("/api/meta").await.1["edit"], true);
    let (s, f) = p.get(&format!("/api/edit/characters/{id}")).await;
    assert_eq!(s, StatusCode::OK, "{f}");
    assert_eq!(f["database"], "test");
    assert_eq!(f["money"], richer(0, 0)["was"]);
    assert_eq!(f["banks"][0]["name"], "Bank of Silvermere");

    let path = format!("/api/edit/characters/{id}/money");
    let (s, r) = p.change(&path, &richer(4_294_967_295, 123)).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(r["stale"], Value::Null);
    assert_eq!(gold(&w, id).await, 4_294_967_295);
    let sum = "SELECT sum(balance * bank + loan) FROM bank_books";
    // the other book and the loan as they were
    assert_eq!(
        w.int(&format!("SELECT CAST(({sum}) AS BIGINT)")).await,
        123 * 8 + 70 * 9 + 40
    );
    // the page shows it without a reload
    let (_, c) = p.get(&format!("/api/characters/{id}")).await;
    assert_eq!(c["money"]["coins"]["gold"], 4_294_967_295_i64);
    // one coin more doesn't fit
    let mut b = richer(4_294_967_296, 123);
    b["was"]["coins"]["gold"] = json!(4_294_967_295_i64);
    let (s, _) = p.change(&path, &b).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_form_filled_before_a_change_saves_nothing() {
    let (w, id) = town().await;
    let p = Page::new(&w, true).await;
    let path = format!("/api/edit/characters/{id}/money");
    w.ok(&["character", "Ysolde", "add", "gold", "1"]).await;
    let (s, r) = p.change(&path, &richer(500, 123)).await;
    assert_eq!(s, StatusCode::CONFLICT, "{r}");
    assert_eq!(gold(&w, id).await, 13);
    // nor may a form open a bank book, or close one
    let mut b = richer(500, 5000);
    b["was"]["coins"]["gold"] = json!(13);
    for books in [
        json!([{"bank": 8, "balance": 5000}]),
        json!([{"bank": 8, "balance": 1}, {"bank": 7, "balance": 1}]),
    ] {
        b["now"]["books"] = books;
        let (s, r) = p.change(&path, &b).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{r}");
    }
    assert_eq!(gold(&w, id).await, 13);
}

#[tokio::test]
async fn nothing_changes_while_the_server_runs() {
    let (w, id) = town().await;
    let p = Page::new(&w, true).await;
    // what a running server holds
    let server = silvermere_tools::edit::lock(w.db.url()).await.unwrap();
    let at = |what: &str| format!("/api/edit/characters/{id}/{what}");
    let gift = json!({"item": 10, "count": 1});
    for (path, body) in [
        (at("money"), richer(500, 1)),
        (at("level"), json!({"was": 0, "now": 5})),
        (at("give"), gift.clone()),
    ] {
        let (s, r) = p.change(&path, &body).await;
        assert_eq!(s, StatusCode::CONFLICT, "{path}: {r}");
        assert!(
            r["error"]
                .as_str()
                .unwrap()
                .contains("the server is running"),
            "{r}"
        );
    }
    for args in [
        &["character", "Ysolde", "add", "gold", "1"][..],
        &["character", "Ysolde", "set", "location", "1/1"],
        &["item", "grant", "broadsword", "Ysolde"],
        &["item", "remove", "broadsword", "Ysolde"],
    ] {
        let e = w.err(args).await;
        assert!(e.contains("the server is running"), "{args:?}: {e}");
    }
    assert_eq!(gold(&w, id).await, 12);
    assert_eq!(w.int("SELECT count(*) FROM character_inventory").await, 0);
    // looking is safe
    w.ok(&["character", "Ysolde", "full"]).await;
    assert_eq!(
        p.get(&format!("/api/edit/characters/{id}")).await.0,
        StatusCode::OK
    );

    server.release().await;
    assert_eq!(p.change(&at("give"), &gift).await.0, StatusCode::OK);
    w.ok(&["character", "Ysolde", "add", "gold", "1"]).await;
    // and each change lets go of the lock, so the server can start
    let g = WriterGuard::try_acquire(w.db.url()).await.unwrap();
    assert!(matches!(g, silvermere_db::TryAcquire::Taken(_)));
}

#[tokio::test]
async fn items_go_where_the_game_puts_them() {
    let (w, id) = town().await;
    let p = Page::new(&w, true).await;
    let path = format!("/api/edit/characters/{id}/give");
    let give = |item: i64, count: i64| json!({"item": item, "count": count});
    for (item, count) in [(10, 2), (11, 2), (12, 1)] {
        let (s, r) = p.change(&path, &give(item, count)).await;
        assert_eq!(s, StatusCode::OK, "{r}");
    }
    let of = |t: &str| format!("SELECT count(*) FROM {t} WHERE character_id = {id}");
    assert_eq!(w.int(&of("character_inventory")).await, 3);
    assert_eq!(w.int(&of("character_keys")).await, 2);
    let wgt = format!("SELECT wgt FROM characters WHERE id = {id}");
    assert_eq!(w.int(&wgt).await, 100 + 60 + 2 + 2);
    assert_eq!(w.int("SELECT active FROM items WHERE number = 12").await, 1);
    // no key slot, no copy of the ring left, no such item, none at all, too many
    for (item, count, want) in [
        (11, 1, 400),
        (12, 1, 400),
        (99, 1, 404),
        (10, 0, 400),
        (10, 101, 400),
    ] {
        let (s, r) = p.change(&path, &give(item, count)).await;
        assert_eq!(s.as_u16(), want, "{item} x {count}: {r}");
    }
    assert_eq!(w.int(&wgt).await, 164);
}

/// Ysolde as a level 9 of class 1 and race 2 (+65 together).
async fn trained() -> (World, i64) {
    let (w, id) = town().await;
    for (table, n, exp) in [("classes", 1, 40), ("races", 2, 25)] {
        w.insert(
            table,
            &[
                ("number", V::I(n)),
                ("name", V::T("one")),
                ("exp", V::I(exp)),
            ],
        )
        .await;
    }
    w.exec(&format!(
        "UPDATE characters SET class = 1, race = 2, level = 9, exp = 86064, exprem = 86064, \
         expbil = 0, cp = 7, lives = 1, randomhp = 30, flags = 8193 WHERE id = {id}"
    ))
    .await;
    (w, id)
}

async fn columns<const N: usize>(w: &World, id: i64, names: [&str; N]) -> [i64; N] {
    let mut out = [0; N];
    for (o, n) in out.iter_mut().zip(names) {
        *o = w
            .int(&format!("SELECT {n} FROM characters WHERE id = {id}"))
            .await;
    }
    out
}

const LEVEL: [&str; 8] = [
    "level", "exp", "expbil", "exprem", "cp", "lives", "randomhp", "flags",
];

#[tokio::test]
async fn a_level_up_gives_what_training_gives() {
    let (w, id) = trained().await;
    let p = Page::new(&w, true).await;
    let (_, f) = p.get(&format!("/api/edit/characters/{id}")).await;
    assert_eq!(f["standing"]["level"], 9);
    assert_eq!(f["standing"]["exp"], 86_064);
    assert_eq!(f["levels"].as_array().unwrap().len(), 255);
    assert_eq!(f["levels"][8], 86_064);
    let to_11 = f["levels"][10].as_i64().unwrap();

    let path = format!("/api/edit/characters/{id}/level");
    let (s, r) = p.change(&path, &json!({"was": 9, "now": 11})).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    // 10 points for level 10 and 15 for 11; 5 lives a level, to 9 at most
    assert_eq!(
        columns(&w, id, LEVEL).await,
        [11, to_11, 0, to_11, 7 + 25, 9, 0, 8193]
    );
    let (_, c) = p.get(&format!("/api/characters/{id}")).await;
    assert_eq!(c["level"], 11);

    // past a billion the pair is split, and the old total wraps
    let (s, r) = p.change(&path, &json!({"was": 11, "now": 80})).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    let [_, exp, bil, rem, ..] = columns(&w, id, LEVEL).await;
    let need = f["levels"][79].as_i64().unwrap();
    assert!(bil > 0, "level 80 needs {need}");
    assert_eq!((bil * 1_000_000_000 + rem, exp), (need, need % (1 << 32)));

    // every level fits the record
    let (s, r) = p.change(&path, &json!({"was": 80, "now": 255})).await;
    assert_eq!(s, StatusCode::OK, "{r}");
}

#[tokio::test]
async fn experience_past_the_level_is_kept_and_an_old_record_is_converted() {
    // no NEWEXP flag: the old total counts, and the pair is what was left there
    let (w, id) = trained().await;
    w.exec(&format!(
        "UPDATE characters SET exp = 5000000, expbil = 3, flags = 1 WHERE id = {id}"
    ))
    .await;
    let p = Page::new(&w, true).await;
    let path = format!("/api/edit/characters/{id}/level");
    let (s, r) = p.change(&path, &json!({"was": 9, "now": 10})).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(
        columns(&w, id, LEVEL).await,
        [10, 5_000_000, 0, 5_000_000, 17, 6, 0, 8193]
    );
}

#[tokio::test]
async fn a_level_down_has_the_game_reset_the_stats() {
    let (w, id) = trained().await;
    let p = Page::new(&w, true).await;
    let path = format!("/api/edit/characters/{id}/level");
    let (s, r) = p.change(&path, &json!({"was": 9, "now": 3})).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    let down = [3, 3300, 0, 3300, -1, 1, 0, 8193];
    assert_eq!(columns(&w, id, LEVEL).await, down);
    // up again before a login: the reset still to come hands out every level's points
    let (s, r) = p.change(&path, &json!({"was": 3, "now": 4})).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(columns(&w, id, ["level", "cp"]).await, [4, -1]);
}

#[tokio::test]
async fn a_level_that_cant_be_set_changes_nothing() {
    let (w, id) = trained().await;
    let p = Page::new(&w, true).await;
    let path = format!("/api/edit/characters/{id}/level");
    let before = columns(&w, id, LEVEL).await;
    for (was, now, want) in [
        (9, 0, StatusCode::BAD_REQUEST),
        (9, 256, StatusCode::BAD_REQUEST),
        (9, 9, StatusCode::BAD_REQUEST),
        (8, 12, StatusCode::CONFLICT),
    ] {
        let (s, r) = p.change(&path, &json!({"was": was, "now": now})).await;
        assert_eq!(s, want, "{was} to {now}: {r}");
    }
    // a race the world doesn't have
    w.exec(&format!("UPDATE characters SET race = 7 WHERE id = {id}"))
        .await;
    let (_, f) = p.get(&format!("/api/edit/characters/{id}")).await;
    assert_eq!(f["levels"], Value::Null);
    let (s, r) = p.change(&path, &json!({"was": 9, "now": 10})).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{r}");
    assert_eq!(columns(&w, id, LEVEL).await, before);
}

#[tokio::test]
async fn a_packs_item_waits_for_its_number() {
    let (mut w, id) = town().await;
    let pack = [
        (
            "packs/forge/pack.toml",
            "name = \"forge\"\nversion = \"0.1.0\"\nrequires = \">=1\"\n",
        ),
        (
            "packs/forge/forge.lua",
            "sm.define.item{ id = 'poker', like = 10, name = 'red-hot poker', weight = 7, limit = 1 }
             sm.define.item{ change = 10, weight = 50 }",
        ),
    ];
    w.scripts_with(&pack);
    let p = Page::new(&w, true).await;
    let path = format!("/api/edit/characters/{id}/give");
    let (_, list) = p.get("/api/items?q=poker").await;
    let n = list[0]["id"].as_i64().unwrap();
    let (s, r) = p.change(&path, &json!({"item": n, "count": 1})).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(
        r["error"].as_str().unwrap().contains("isn't settled"),
        "{r}"
    );
    // a stock item is given all the same, with the weight the pack gave it
    let wgt = format!("SELECT wgt FROM characters WHERE id = {id}");
    assert_eq!(
        p.change(&path, &json!({"item": 10, "count": 1})).await.0,
        StatusCode::OK
    );
    assert_eq!(w.int(&wgt).await, 150);

    // the server has started once: it wrote the number down
    let lock = format!("item forge:poker = {n}\n");
    w.scripts_with(&[pack[0], pack[1], ("ids.lock", &lock)]);
    let p = Page::new(&w, true).await;
    let (s, r) = p.change(&path, &json!({"item": n, "count": 1})).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(w.int(&wgt).await, 157);
    assert_eq!(
        w.int(&format!(
            "SELECT item FROM character_inventory WHERE character_id = {id} AND slot = 1"
        ))
        .await,
        n
    );
    // its limit counts, though the game's database has no such item
    let (s, _) = p.change(&path, &json!({"item": n, "count": 1})).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn only_an_editing_page_and_only_from_itself() {
    let (w, id) = town().await;
    let path = format!("/api/edit/characters/{id}/money");
    let p = Page::new(&w, false).await;
    assert_eq!(p.get("/api/meta").await.1["edit"], false);
    assert_eq!(
        p.get(&format!("/api/edit/characters/{id}")).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        p.change(&path, &richer(500, 1)).await.0,
        StatusCode::FORBIDDEN
    );
    let p = Page::new(&w, true).await;
    for origin in [None, Some("http://example.com"), Some("null")] {
        let (s, r) = p.post(&path, &richer(500, 1), origin).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{origin:?}: {r}");
    }
    assert_eq!(gold(&w, id).await, 12);
    assert_eq!(
        p.get("/api/edit/characters/999").await.0,
        StatusCode::NOT_FOUND
    );

    // a page others can reach is never an editing one
    let e = w.err(&["serve", "--edit", "--listen", "0.0.0.0:0"]).await;
    assert!(e.contains("only this machine"), "{e}");
    assert!(e.contains("--in-container"), "{e}");
}

/// The kinds of write in the server's save queue: a new one doesn't compile here until it has
/// a name, and that name fails the test below until `REWRITTEN` has it.
macro_rules! kinds {
    ($($p:pat => $name:literal),* $(,)?) => {
        #[allow(dead_code)]
        fn kind(w: &Write) -> &'static str {
            match w { $($p => $name),* }
        }
        const KINDS: &[&str] = &[$($name),*];
    };
}
kinds! {
    Write::RoomState(_) => "RoomState",
    Write::ShopStock(_) => "ShopStock",
    Write::MonsterState(_) => "MonsterState",
    Write::ItemActive { .. } => "ItemActive",
    Write::ActiveMonsterInsert(_) | Write::ActiveMonsterUpdate(_) | Write::ActiveMonsterDelete(_)
        => "ActiveMonster",
    Write::Character { .. } => "Character",
    Write::Profile { .. } => "Profile",
    Write::EvilPoints { .. } | Write::EvilPointsDelete(_) => "EvilPoints",
    Write::ScriptState { .. } => "ScriptState",
    Write::ScriptWorldState { .. } => "ScriptWorldState",
    Write::PackRow { .. } => "PackRow",
    Write::BankBook { .. } | Write::BankBookDelete { .. } => "BankBook",
    Write::Gang(_) | Write::GangDelete(_) => "Gang",
    Write::ItemOwnershipInsert(_) | Write::ItemOwnershipDelete(_) => "ItemOwnership",
    Write::Event(_) => "Event",
}

#[tokio::test]
async fn every_table_the_server_rewrites_is_listed() {
    let listed: Vec<&str> = REWRITTEN.iter().map(|(k, _)| *k).collect();
    assert_eq!(listed, KINDS);
    let w = world().await;
    for t in REWRITTEN.iter().flat_map(|(_, t)| *t) {
        // it's there: a wrong name would be an error
        w.int(&format!("SELECT count(*) FROM {t}")).await;
    }
}
