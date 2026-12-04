//! `smt item grant` and `smt item remove`.

mod common;
use common::{V, World, world};

async fn item(w: &World, n: i64, name: &'static str, cols: &[(&str, V)]) {
    let mut all = vec![("number", V::I(n)), ("name", V::T(name))];
    for (c, v) in cols {
        all.push((
            c,
            match v {
                V::I(i) => V::I(*i),
                V::T(s) => V::T(s),
                V::S(s) => V::S(s.clone()),
            },
        ));
    }
    w.insert("items", &all).await;
}

/// A character, a sword, a key, a limited ring, a torch.
async fn setup() -> (World, i64) {
    let w = world().await;
    item(
        &w,
        10,
        "broadsword",
        &[
            ("weight", V::I(30)),
            ("charges", V::I(-1)),
            ("item_type", V::I(1)),
        ],
    )
    .await;
    item(
        &w,
        11,
        "brass key",
        &[
            ("weight", V::I(1)),
            ("charges", V::I(3)),
            ("item_type", V::I(7)),
        ],
    )
    .await;
    item(
        &w,
        12,
        "ring of life",
        &[
            ("weight", V::I(2)),
            ("limit_copies", V::I(2)),
            ("item_type", V::I(0)),
        ],
    )
    .await;
    item(
        &w,
        13,
        "torch",
        &[
            ("weight", V::I(5)),
            ("charges", V::I(40)),
            ("item_type", V::I(6)),
        ],
    )
    .await;
    let id = w
        .character(
            "Ysolde",
            "Varr",
            &[
                ("nkeyslots", V::I(2)),
                ("wgt", V::I(100)),
                ("maxhp", V::I(50)),
                ("hp", V::I(40)),
                ("readied", V::I(-1)),
            ],
        )
        .await;
    (w, id)
}

async fn slots(w: &World, table: &str, id: i64) -> Vec<(i64, i64, i64)> {
    let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
        "SELECT slot, item, uses FROM {table} WHERE character_id = {id} ORDER BY slot"
    )))
    .fetch_all(&w.db.pool())
    .await
    .unwrap();
    use sqlx::Row;
    rows.iter()
        .map(|r| {
            (
                r.get::<i64, _>("slot"),
                r.get::<i64, _>("item"),
                r.get::<i64, _>("uses"),
            )
        })
        .collect()
}

async fn col(w: &World, id: i64, c: &str) -> i64 {
    w.int(&format!("SELECT {c} FROM characters WHERE id = {id}"))
        .await
}

async fn exec(w: &World, sql: &str) {
    sqlx::query(sqlx::AssertSqlSafe(sql.to_string()))
        .execute(&w.db.pool())
        .await
        .unwrap();
}

#[tokio::test]
async fn grant_fills_the_first_free_slots_with_new_copies() {
    let (w, id) = setup().await;
    exec(
        &w,
        &format!("INSERT INTO character_inventory VALUES ({id}, 0, 13, 9)"),
    )
    .await;
    exec(
        &w,
        &format!("INSERT INTO character_inventory VALUES ({id}, 2, 13, 9)"),
    )
    .await;
    let out = w.ok(&["item", "grant", "broadsword", "Ysolde", "2"]).await;
    assert_eq!(out, "Ysolde Varr given 2 x broadsword (10).");
    assert_eq!(
        slots(&w, "character_inventory", id).await,
        [(0, 13, 9), (1, 10, -1), (2, 13, 9), (3, 10, -1)]
    );
    assert_eq!(col(&w, id, "wgt").await, 160);
    // one by default, by number
    w.ok(&["item", "grant", "13", &id.to_string()]).await;
    assert_eq!(slots(&w, "character_inventory", id).await[4], (4, 13, 40));
}

#[tokio::test]
async fn keys_go_on_the_key_ring_within_its_slots() {
    let (w, id) = setup().await;
    w.ok(&["item", "grant", "brass key", "Ysolde", "2"]).await;
    assert_eq!(
        slots(&w, "character_keys", id).await,
        [(0, 11, 3), (1, 11, 3)]
    );
    assert!(slots(&w, "character_inventory", id).await.is_empty());
    let e = w.err(&["item", "grant", "brass key", "Ysolde"]).await;
    assert_eq!(e, "Ysolde Varr has 0 free key slots");
}

#[tokio::test]
async fn a_full_inventory_refuses_and_changes_nothing() {
    let (w, id) = setup().await;
    for slot in 0..98 {
        exec(
            &w,
            &format!("INSERT INTO character_inventory VALUES ({id}, {slot}, 13, 1)"),
        )
        .await;
    }
    let e = w.err(&["item", "grant", "broadsword", "Ysolde", "3"]).await;
    assert_eq!(e, "Ysolde Varr has 2 free inventory slots");
    assert_eq!(slots(&w, "character_inventory", id).await.len(), 98);
    assert_eq!(col(&w, id, "wgt").await, 100);
    w.ok(&["item", "grant", "broadsword", "Ysolde", "2"]).await;
    assert_eq!(slots(&w, "character_inventory", id).await.len(), 100);
}

#[tokio::test]
async fn limited_items_record_their_holder_and_need_a_copy_free() {
    let (w, id) = setup().await;
    w.ok(&["item", "grant", "ring of life", "Ysolde"]).await;
    assert_eq!(w.int("SELECT active FROM items WHERE number = 12").await, 1);
    assert_eq!(
        w.int("SELECT COUNT(*) FROM item_ownership WHERE itemnum = 12 AND owntype = 1 AND userid = 'ysolde'").await,
        1
    );
    let e = w
        .err(&["item", "grant", "ring of life", "Ysolde", "2"])
        .await;
    assert_eq!(e, "ring of life is limited to 2 copies and 1 are in play");
    w.ok(&["item", "grant", "ring of life", "Ysolde"]).await;
    assert_eq!(w.int("SELECT active FROM items WHERE number = 12").await, 2);
    assert_eq!(
        w.int("SELECT COUNT(DISTINCT id) FROM item_ownership").await,
        2
    );
    assert_eq!(slots(&w, "character_inventory", id).await.len(), 2);
    // removing gives a copy back
    w.ok(&["item", "remove", "ring of life", "Ysolde"]).await;
    assert_eq!(w.int("SELECT active FROM items WHERE number = 12").await, 1);
    assert_eq!(w.int("SELECT COUNT(*) FROM item_ownership").await, 1);
}

#[tokio::test]
async fn remove_takes_up_to_the_count_inventory_first() {
    let (w, id) = setup().await;
    exec(
        &w,
        &format!("INSERT INTO character_inventory VALUES ({id}, 3, 11, 1)"),
    )
    .await;
    exec(
        &w,
        &format!("INSERT INTO character_keys VALUES ({id}, 0, 11, 2)"),
    )
    .await;
    exec(
        &w,
        &format!("INSERT INTO character_keys VALUES ({id}, 1, 11, 2)"),
    )
    .await;
    let out = w.ok(&["item", "remove", "brass key", "Ysolde", "2"]).await;
    assert_eq!(out, "Ysolde Varr lost 2 x brass key (11).");
    assert!(slots(&w, "character_inventory", id).await.is_empty());
    assert_eq!(slots(&w, "character_keys", id).await, [(1, 11, 2)]);
    assert_eq!(col(&w, id, "wgt").await, 98);
    // more than are carried: what there is
    let out = w.ok(&["item", "remove", "brass key", "Ysolde", "5"]).await;
    assert_eq!(out, "Ysolde Varr lost 1 x brass key (11).");
    let e = w.err(&["item", "remove", "brass key", "Ysolde"]).await;
    assert_eq!(e, "Ysolde Varr has no brass key");
}

#[tokio::test]
async fn a_key_past_the_ring_isnt_reached() {
    let (w, id) = setup().await;
    exec(
        &w,
        &format!("INSERT INTO character_keys VALUES ({id}, 4, 11, 2)"),
    )
    .await;
    assert_eq!(
        w.err(&["item", "remove", "brass key", "Ysolde"]).await,
        "Ysolde Varr has no brass key"
    );
}

#[tokio::test]
async fn the_last_copy_of_a_wielded_or_worn_item_comes_off_with_its_abilities() {
    let (w, id) = setup().await;
    // the ring gives 10 hit points and teaches spell 7
    exec(&w, "INSERT INTO item_abilities VALUES (12, 0, 88, 10)").await;
    exec(&w, "INSERT INTO item_abilities VALUES (12, 1, 160, 7)").await;
    exec(
        &w,
        &format!("INSERT INTO character_spellbook VALUES ({id}, 0, 7)"),
    )
    .await;
    exec(
        &w,
        &format!("INSERT INTO character_spellbook VALUES ({id}, 1, 8)"),
    )
    .await;
    exec(
        &w,
        &format!("INSERT INTO character_inventory VALUES ({id}, 0, 12, 0)"),
    )
    .await;
    exec(
        &w,
        &format!("INSERT INTO character_inventory VALUES ({id}, 1, 12, 0)"),
    )
    .await;
    exec(
        &w,
        &format!("INSERT INTO character_worn VALUES ({id}, 5, 12, 0)"),
    )
    .await;
    exec(
        &w,
        &format!("INSERT INTO character_inventory VALUES ({id}, 2, 10, -1)"),
    )
    .await;
    exec(
        &w,
        &format!("UPDATE characters SET weapon = 10 WHERE id = {id}"),
    )
    .await;
    // a copy left: still worn
    w.ok(&["item", "remove", "ring of life", "Ysolde"]).await;
    assert_eq!(slots(&w, "character_worn", id).await, [(5, 12, 0)]);
    assert_eq!(col(&w, id, "maxhp").await, 50);
    // the last one
    w.ok(&["item", "remove", "ring of life", "Ysolde"]).await;
    assert!(slots(&w, "character_worn", id).await.is_empty());
    assert_eq!(
        (col(&w, id, "maxhp").await, col(&w, id, "hp").await),
        (40, 30)
    );
    assert_eq!(
        w.int(&format!(
            "SELECT COUNT(*) FROM character_spellbook WHERE character_id = {id}"
        ))
        .await,
        1
    );
    // the wielded sword
    w.ok(&["item", "remove", "broadsword", "Ysolde"]).await;
    assert_eq!(col(&w, id, "weapon").await, 0);
}

#[tokio::test]
async fn a_readied_light_takes_its_light_with_it() {
    let (w, id) = setup().await;
    exec(&w, "INSERT INTO item_abilities VALUES (13, 0, 54, 6)").await;
    exec(
        &w,
        &format!("INSERT INTO character_inventory VALUES ({id}, 0, 13, 9)"),
    )
    .await;
    exec(
        &w,
        &format!("INSERT INTO character_inventory VALUES ({id}, 1, 13, 40)"),
    )
    .await;
    exec(
        &w,
        &format!("UPDATE characters SET readied = 1, light = 6 WHERE id = {id}"),
    )
    .await;
    // the first copy isn't the readied one
    w.ok(&["item", "remove", "torch", "Ysolde"]).await;
    assert_eq!(
        (col(&w, id, "readied").await, col(&w, id, "light").await),
        (1, 6)
    );
    w.ok(&["item", "remove", "torch", "Ysolde"]).await;
    assert_eq!(
        (col(&w, id, "readied").await, col(&w, id, "light").await),
        (-1, 0)
    );
}

#[tokio::test]
async fn unknown_items_characters_and_counts() {
    let (w, _) = setup().await;
    assert_eq!(
        w.err(&["item", "grant", "mithril", "Ysolde"]).await,
        "no item mithril"
    );
    assert_eq!(
        w.err(&["item", "grant", "torch", "Zed"]).await,
        "no character Zed"
    );
    assert!(
        w.smt(&["item", "grant", "torch", "Ysolde", "0"])
            .await
            .is_err()
    );
    assert!(
        w.smt(&["item", "remove", "torch", "Ysolde", "-1"])
            .await
            .is_err()
    );
}

#[tokio::test]
async fn the_weight_carried_wraps_at_16_bits_as_the_game_keeps_it() {
    let (w, id) = setup().await;
    exec(
        &w,
        &format!("UPDATE characters SET wgt = 65530 WHERE id = {id}"),
    )
    .await;
    w.ok(&["item", "grant", "broadsword", "Ysolde"]).await;
    assert_eq!(col(&w, id, "wgt").await, 24);
    w.ok(&["item", "remove", "broadsword", "Ysolde"]).await;
    assert_eq!(col(&w, id, "wgt").await, 65530);
}

#[tokio::test]
async fn several_limited_copies_at_once() {
    let (w, _) = setup().await;
    w.ok(&["item", "grant", "ring of life", "Ysolde", "2"])
        .await;
    assert_eq!(w.int("SELECT active FROM items WHERE number = 12").await, 2);
    assert_eq!(
        w.int("SELECT COUNT(DISTINCT id) FROM item_ownership").await,
        2
    );
}

#[tokio::test]
async fn abilities_come_off_once_for_each_place_the_item_was_on() {
    let (w, id) = setup().await;
    // a sword giving 5 hit points, wielded and worn in two slots (sic: the game counts
    // each)
    exec(&w, "INSERT INTO item_abilities VALUES (10, 0, 88, 5)").await;
    exec(
        &w,
        &format!("INSERT INTO character_inventory VALUES ({id}, 0, 10, -1)"),
    )
    .await;
    exec(
        &w,
        &format!("INSERT INTO character_worn VALUES ({id}, 1, 10, 0)"),
    )
    .await;
    exec(
        &w,
        &format!("INSERT INTO character_worn VALUES ({id}, 2, 10, 0)"),
    )
    .await;
    exec(
        &w,
        &format!("UPDATE characters SET weapon = 10 WHERE id = {id}"),
    )
    .await;
    w.ok(&["item", "remove", "broadsword", "Ysolde"]).await;
    assert_eq!(col(&w, id, "maxhp").await, 35);
}

#[tokio::test]
async fn the_copies_in_play_never_go_below_0() {
    let (w, id) = setup().await;
    exec(
        &w,
        &format!("INSERT INTO character_inventory VALUES ({id}, 0, 12, 0)"),
    )
    .await;
    w.ok(&["item", "remove", "ring of life", "Ysolde"]).await;
    assert_eq!(w.int("SELECT active FROM items WHERE number = 12").await, 0);
}

#[tokio::test]
async fn an_empty_row_left_in_a_slot_is_a_free_slot() {
    let (w, id) = setup().await;
    exec(
        &w,
        &format!("INSERT INTO character_inventory VALUES ({id}, 0, 0, -1)"),
    )
    .await;
    w.ok(&["item", "grant", "broadsword", "Ysolde"]).await;
    assert_eq!(slots(&w, "character_inventory", id).await, [(0, 10, -1)]);
}
