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

/// Two characters, a class and a race, and the room one stands in.
async fn seeded() -> (common::World, i64, i64) {
    let w = world().await;
    w.insert(
        "classes",
        &[
            ("number", V::I(12)),
            ("name", V::T("Mage")),
            ("exp", V::I(20)),
        ],
    )
    .await;
    w.insert(
        "races",
        &[
            ("number", V::I(3)),
            ("name", V::T("Elf")),
            ("exp", V::I(30)),
        ],
    )
    .await;
    w.insert(
        "rooms",
        &[
            ("map", V::I(1)),
            ("room", V::I(14)),
            ("name", V::T("Silvermere, Town Square")),
        ],
    )
    .await;
    let ysolde = w
        .character(
            "Ysolde",
            "Varr",
            &[
                ("class", V::I(12)),
                ("race", V::I(3)),
                ("level", V::I(1)),
                ("map", V::I(1)),
                ("room", V::I(14)),
                ("exprem", V::I(400)),
                ("exp", V::I(400)),
                ("gold", V::I(12)),
                ("silver", V::I(3)),
                ("copper", V::I(5)),
                ("evil", V::I(-300)),
            ],
        )
        .await;
    let odo = w
        .character(
            "Odo",
            "",
            &[
                ("class", V::I(99)),
                ("level", V::I(5)),
                ("map", V::I(2)),
                ("room", V::I(7)),
                ("evil", V::I(250)),
            ],
        )
        .await;
    (w, ysolde, odo)
}

/// The cells of the table row that starts with `id`.
fn row(out: &str, id: i64) -> Vec<String> {
    out.lines()
        .find(|l| l.starts_with(&format!("│ {id} ")))
        .unwrap_or_else(|| panic!("no row {id}:\n{out}"))
        .trim_matches('│')
        .split('┆')
        .map(|c| c.trim().to_string())
        .collect()
}

#[tokio::test]
async fn characters_full_shows_the_sheet() {
    let (w, ysolde, odo) = seeded().await;
    let out = w.ok(&["characters", "full"]).await;
    for h in [
        "Class",
        "Level",
        "Map",
        "Room",
        "Wealth",
        "Exp",
        "To next",
        "Alignment",
    ] {
        assert!(out.contains(h), "{h}:\n{out}");
    }
    // 1,000 experience for level 2, plus the class's 20% and race's 30%: 1,500, 400 had
    assert_eq!(
        row(&out, ysolde),
        [
            &ysolde.to_string(),
            "Ysolde Varr",
            "Mage",
            "1",
            "1",
            "14",
            "12.35g",
            "400",
            "1100",
            "Saint"
        ]
    );
    // no such class: the class and what's needed are unknown
    assert_eq!(
        row(&out, odo),
        [
            &odo.to_string(),
            "Odo",
            "?",
            "5",
            "2",
            "7",
            "0c",
            "0",
            "?",
            "FIEND"
        ]
    );
}

#[tokio::test]
async fn characters_locations_names_the_room() {
    let (w, ysolde, odo) = seeded().await;
    let out = w.ok(&["characters", "locations"]).await;
    assert_eq!(
        row(&out, ysolde),
        [
            &ysolde.to_string(),
            "Ysolde Varr",
            "1",
            "14",
            "Silvermere, Town Square"
        ]
    );
    assert_eq!(
        row(&out, odo),
        [&odo.to_string(), "Odo", "2", "7", "(no such room)"]
    );
}

#[tokio::test]
async fn one_character_by_id_or_name() {
    let (w, ysolde, odo) = seeded().await;
    for who in [
        ysolde.to_string(),
        "Ysolde".into(),
        "ysol".into(),
        "Y".into(),
    ] {
        let out = w.ok(&["character", &who]).await;
        assert_eq!(
            row(&out, ysolde),
            [&ysolde.to_string(), "Ysolde Varr"],
            "{who}"
        );
        assert!(!out.contains("Odo"), "{who}: {out}");
    }
    let out = w.ok(&["character", "odo", "full"]).await;
    assert_eq!(row(&out, odo)[9], "FIEND");
    assert!(!out.contains("Ysolde"));
    let out = w.ok(&["character", "Ysolde", "locations"]).await;
    assert_eq!(row(&out, ysolde)[4], "Silvermere, Town Square");
}

#[tokio::test]
async fn an_exact_name_beats_an_earlier_partial_one() {
    let w = world().await;
    let odom = w.character("Odom", "", &[]).await;
    let odo = w.character("Odo", "", &[]).await;
    assert!(odom < odo);
    let out = w.ok(&["character", "odo"]).await;
    assert_eq!(row(&out, odo)[1], "Odo");
    // a partial name takes the first by ID
    let out = w.ok(&["character", "od"]).await;
    assert_eq!(row(&out, odom)[1], "Odom");
}

#[tokio::test]
async fn nobody_matching_is_an_error() {
    let (w, _, _) = seeded().await;
    assert_eq!(w.err(&["character", "Zed"]).await, "no character Zed");
    assert_eq!(w.err(&["character", "999"]).await, "no character 999");
    // LIKE's wildcards are taken as letters
    assert_eq!(w.err(&["character", "%"]).await, "no character %");
    assert_eq!(w.err(&["character", "_do"]).await, "no character _do");
}
