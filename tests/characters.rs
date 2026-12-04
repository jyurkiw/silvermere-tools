//! `smt characters`.

mod common;
use common::{V, world};

#[tokio::test]
async fn characters_lists_each_ones_id_and_full_name() {
    let w = world().await;
    let a = w.character("Ysolde", "Varr", &[]).await;
    let b = w.character("Odo", "", &[("level", V::I(3))]).await;
    let out = w.ok(&["characters"]).await;
    assert!(out.contains("ID") && out.contains("Name"), "{out}");
    assert!(out.contains(&format!("│ {a}  ┆ Ysolde Varr")), "{out}");
    assert!(out.contains(&format!("│ {b}  ┆ Odo ")), "{out}");
    assert!(
        out.find("Ysolde").unwrap() < out.find("Odo").unwrap(),
        "by id"
    );
}

#[tokio::test]
async fn an_empty_world_is_an_empty_table() {
    let w = world().await;
    let out = w.ok(&["characters"]).await;
    assert!(out.contains("Name") && !out.contains('1'), "{out}");
}
