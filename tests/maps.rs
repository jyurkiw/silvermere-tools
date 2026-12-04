//! `smt map list`, `smt map <map> list` and `smt map <map> search`.

mod common;
use common::{V, World, world};

fn rows(out: &str) -> Vec<Vec<String>> {
    out.lines()
        .filter(|l| l.starts_with('│'))
        .skip(1)
        .map(|l| {
            l.trim_matches('│')
                .split('┆')
                .map(|c| c.trim().to_string())
                .collect()
        })
        .collect()
}

async fn room(w: &World, map: i64, room: i64, name: &'static str, ty: i64, specmon: i64) {
    w.insert(
        "rooms",
        &[
            ("map", V::I(map)),
            ("room", V::I(room)),
            ("name", V::T(name)),
            ("room_type", V::I(ty)),
            ("specmon", V::I(specmon)),
        ],
    )
    .await;
}

async fn atlas() -> World {
    let w = world().await;
    w.insert(
        "monsters",
        &[("number", V::I(31)), ("name", V::T("tasloi chief"))],
    )
    .await;
    room(&w, 1, 1, "Town Square", 0, 0).await;
    room(&w, 1, 2, "Darkwood Forest", 0, 0).await;
    room(&w, 1, 3, "Darkwood Forest", 3, 0).await;
    room(&w, 1, 4, "Darkwood Forest, Clearing", 0, 0).await;
    room(&w, 16, 12, "Tasloi Village, Dead End", 3, 0).await;
    room(&w, 16, 24, "Tasloi Village, Meeting Pit", 0, 31).await;
    room(&w, 16, 25, "Tasloi Village", 0, 77).await;
    room(&w, 16, 30, "Jungle Path", 0, 0).await;
    w
}

#[tokio::test]
async fn map_list_counts_rooms_and_names_the_commonest() {
    let w = atlas().await;
    assert_eq!(
        rows(&w.ok(&["map", "list"]).await),
        [["1", "4", "Darkwood Forest"], ["16", "4", "Jungle Path"]]
    );
}

#[tokio::test]
async fn a_maps_room_names_with_counts() {
    let w = atlas().await;
    assert_eq!(
        rows(&w.ok(&["map", "1", "list"]).await),
        [
            ["Darkwood Forest", "2"],
            ["Darkwood Forest, Clearing", "1"],
            ["Town Square", "1"]
        ]
    );
}

#[tokio::test]
async fn search_shows_rooms_their_npc_and_lairs() {
    let w = atlas().await;
    assert_eq!(
        rows(&w.ok(&["map", "16", "search", "tasloi"]).await),
        [
            ["12", "Tasloi Village, Dead End", "-", "true"],
            ["24", "Tasloi Village, Meeting Pit", "tasloi chief", "false"],
            ["25", "Tasloi Village", "#77 (missing)", "false"]
        ]
    );
    assert_eq!(
        rows(&w.ok(&["map", "16", "search", "*village"]).await),
        [["25", "Tasloi Village", "#77 (missing)", "false"]]
    );
    // only that map's rooms
    assert!(rows(&w.ok(&["map", "16", "search", "forest"]).await).is_empty());
    assert_eq!(
        rows(&w.ok(&["map", "1", "search", "forest"]).await).len(),
        3
    );
}

#[tokio::test]
async fn unknown_maps_and_a_search_with_no_map() {
    let w = atlas().await;
    assert_eq!(w.err(&["map", "7", "list"]).await, "there is no map 7");
    assert_eq!(
        w.err(&["map", "7", "search", "x"]).await,
        "there is no map 7"
    );
    assert_eq!(
        w.err(&["map", "one", "list"]).await,
        "one isn't a map number"
    );
    assert_eq!(
        w.err(&["map", "search", "x"]).await,
        "which map? smt map <map> search <pattern>"
    );
}
