//! `smt character <who> add ...` and `set location`.

mod common;
use common::{V, world};

#[tokio::test]
async fn coins_are_added_to_the_ones_carried() {
    let w = world().await;
    let id = w.character("Ysolde", "Varr", &[("gold", V::I(12))]).await;
    let out = w.ok(&["character", "ysolde", "add", "gold", "30"]).await;
    assert_eq!(out, "Ysolde Varr: 30 gold added, 42 now.");
    for (coin, n) in [("copper", 1), ("silver", 2), ("platinum", 4), ("runic", 5)] {
        w.ok(&["character", &id.to_string(), "add", coin, &n.to_string()])
            .await;
        let got = w
            .int(&format!("SELECT {coin} FROM characters WHERE id = {id}"))
            .await;
        assert_eq!(got, n, "{coin}");
    }
    assert_eq!(
        w.int(&format!("SELECT gold FROM characters WHERE id = {id}"))
            .await,
        42,
        "the others untouched"
    );
}

#[tokio::test]
async fn no_more_coins_than_32_bits_hold() {
    let w = world().await;
    let id = w
        .character("Ysolde", "", &[("gold", V::I(4_294_967_290))])
        .await;
    w.ok(&["character", "Ysolde", "add", "gold", "5"]).await;
    let e = w.err(&["character", "Ysolde", "add", "gold", "1"]).await;
    assert!(e.contains("more than a character can carry"), "{e}");
    assert_eq!(
        w.int(&format!("SELECT gold FROM characters WHERE id = {id}"))
            .await,
        4_294_967_295
    );
}

#[tokio::test]
async fn amounts_are_whole_and_positive() {
    let w = world().await;
    w.character("Ysolde", "", &[]).await;
    assert!(
        w.smt(&["character", "Ysolde", "add", "gold", "-5"])
            .await
            .is_err()
    );
    assert!(
        w.smt(&["character", "Ysolde", "add", "gold", "1.5"])
            .await
            .is_err()
    );
    assert!(
        w.smt(&["character", "Ysolde", "add", "mithril", "1"])
            .await
            .is_err()
    );
}

#[tokio::test]
async fn experience_goes_to_the_total_and_the_billions_pair() {
    let w = world().await;
    let id = w
        .character(
            "Ysolde",
            "",
            &[
                ("exp", V::I(4_294_967_000)),
                ("expbil", V::I(4)),
                ("exprem", V::I(999_999_900)),
            ],
        )
        .await;
    let out = w.ok(&["character", "Ysolde", "add", "xp", "1500"]).await;
    assert_eq!(out, "Ysolde: 1500 experience added, 5000001400 now.");
    let q = |c: &str| format!("SELECT {c} FROM characters WHERE id = {id}");
    assert_eq!(w.int(&q("expbil")).await, 5);
    assert_eq!(w.int(&q("exprem")).await, 1400);
    // the old 32-bit total wraps, as in the game
    assert_eq!(w.int(&q("exp")).await, 1204);
    // and it shows on the sheet
    let out = w.ok(&["character", "Ysolde", "full"]).await;
    assert!(out.contains("5000001400"), "{out}");
}

#[tokio::test]
async fn experience_past_a_billion_at_once() {
    let w = world().await;
    let id = w.character("Ysolde", "", &[]).await;
    w.ok(&["character", "Ysolde", "add", "xp", "2500000007"])
        .await;
    let q = |c: &str| format!("SELECT {c} FROM characters WHERE id = {id}");
    assert_eq!(w.int(&q("expbil")).await, 2);
    assert_eq!(w.int(&q("exprem")).await, 500_000_007);
    assert_eq!(w.int(&q("exp")).await, 2_500_000_007);
}

async fn with_rooms() -> (common::World, i64) {
    let w = world().await;
    for (map, room, name) in [(1, 14, "Town Square"), (12, 2096, "Black Fort, Gate")] {
        w.insert(
            "rooms",
            &[
                ("map", V::I(map)),
                ("room", V::I(room)),
                ("name", V::T(name)),
            ],
        )
        .await;
    }
    let id = w
        .character("Ysolde", "Varr", &[("map", V::I(1)), ("room", V::I(14))])
        .await;
    (w, id)
}

#[tokio::test]
async fn set_location_moves_the_character_to_a_room_that_exists() {
    let (w, id) = with_rooms().await;
    let out = w
        .ok(&["character", "Ysolde", "set", "location", "12/2096"])
        .await;
    assert_eq!(out, "Ysolde Varr is now in 12/2096, Black Fort, Gate.");
    let q = |c: &str| format!("SELECT {c} FROM characters WHERE id = {id}");
    assert_eq!(
        (w.int(&q("map")).await, w.int(&q("room")).await),
        (12, 2096)
    );
}

#[tokio::test]
async fn set_location_refuses_a_map_or_room_that_doesnt_exist() {
    let (w, id) = with_rooms().await;
    let e = w
        .err(&["character", "Ysolde", "set", "location", "1/15"])
        .await;
    assert_eq!(e, "invalid room: map 1 has no room 15");
    let e = w
        .err(&["character", "Ysolde", "set", "location", "7/14"])
        .await;
    assert_eq!(e, "invalid map: there is no map 7");
    let e = w
        .err(&["character", "Ysolde", "set", "location", "1-14"])
        .await;
    assert!(e.contains("isn't a map/room"), "{e}");
    let q = |c: &str| format!("SELECT {c} FROM characters WHERE id = {id}");
    assert_eq!((w.int(&q("map")).await, w.int(&q("room")).await), (1, 14));
}

#[tokio::test]
async fn changes_to_nobody_are_errors() {
    let (w, _) = with_rooms().await;
    assert_eq!(
        w.err(&["character", "Zed", "add", "gold", "1"]).await,
        "no character Zed"
    );
    assert_eq!(
        w.err(&["character", "Zed", "set", "location", "1/14"])
            .await,
        "no character Zed"
    );
}
