//! `smt monster search|display|location`.

mod common;
use common::{V, World, world};

async fn monster(w: &World, n: i64, name: &'static str, cols: &[(&str, V)]) {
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
    w.insert("monsters", &all).await;
}

async fn lair(w: &World, map: i64, room: i64, name: &'static str, cols: &[(&str, V)]) {
    let mut all = vec![
        ("map", V::I(map)),
        ("room", V::I(room)),
        ("name", V::T(name)),
    ];
    if !cols.iter().any(|(c, _)| *c == "room_type") {
        all.push(("room_type", V::I(3)));
    }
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
    w.insert("rooms", &all).await;
}

/// The table rows (cells) of `out`.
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

async fn bestiary() -> World {
    let w = world().await;
    monster(
        &w,
        1,
        "giant rat",
        &[
            ("exp", V::I(9)),
            ("level", V::I(1)),
            ("maxhp", V::I(12)),
            ("montype", V::I(6)),
            ("genindex", V::I(1)),
        ],
    )
    .await;
    monster(
        &w,
        2,
        "giant rattlesnake",
        &[
            ("exp", V::I(65)),
            ("level", V::I(5)),
            ("maxhp", V::I(125)),
            ("ac", V::I(20)),
            ("montype", V::I(6)),
            ("genindex", V::I(4)),
        ],
    )
    .await;
    monster(
        &w,
        3,
        "Rat_King",
        &[("montype", V::I(7)), ("genindex", V::I(1))],
    )
    .await;
    w
}

#[tokio::test]
async fn search_matches_anywhere_with_kill_experience() {
    let w = bestiary().await;
    let out = w.ok(&["monster", "search", "RAT"]).await;
    assert_eq!(
        rows(&out),
        [
            ["1", "giant rat", "9", "12", "0"],
            ["2", "giant rattlesnake", "325", "125", "20"],
            ["3", "Rat_King", "0", "0", "0"]
        ]
    );
    assert!(out.contains("XP") && out.contains("AC"));
}

#[tokio::test]
async fn search_patterns_match_the_whole_name() {
    let w = bestiary().await;
    let names =
        |out: String| -> Vec<String> { rows(&out).into_iter().map(|r| r[1].clone()).collect() };
    assert_eq!(names(w.ok(&["mon", "search", "*rat"]).await), ["giant rat"]);
    assert_eq!(
        names(w.ok(&["mon", "search", "giant rat??*"]).await),
        ["giant rattlesnake"]
    );
    // _ is a letter, not a wildcard
    assert_eq!(names(w.ok(&["mon", "search", "t_k"]).await), ["Rat_King"]);
    assert!(rows(&w.ok(&["mon", "search", "orc"]).await).is_empty());
}

#[tokio::test]
async fn display_shows_the_record_with_names_for_numbers() {
    let w = bestiary().await;
    w.insert(
        "items",
        &[("number", V::I(40)), ("name", V::T("rusty dagger"))],
    )
    .await;
    w.insert(
        "spells",
        &[("number", V::I(7)), ("name", V::T("poison bite"))],
    )
    .await;
    w.insert(
        "monster_attacks",
        &[
            ("monster", V::I(1)),
            ("slot", V::I(0)),
            ("kind", V::I(1)),
            ("accuracy", V::I(10)),
            ("pct", V::I(80)),
            ("min", V::I(2)),
            ("max", V::I(10)),
            ("energy", V::I(1000)),
        ],
    )
    .await;
    w.insert(
        "monster_attacks",
        &[
            ("monster", V::I(1)),
            ("slot", V::I(1)),
            ("kind", V::I(2)),
            ("accuracy", V::I(7)),
            ("pct", V::I(100)),
            ("min", V::I(30)),
            ("max", V::I(5)),
        ],
    )
    .await;
    // an empty slot left in the record
    w.insert(
        "monster_attacks",
        &[("monster", V::I(1)), ("slot", V::I(2)), ("kind", V::I(1))],
    )
    .await;
    w.insert(
        "monster_items",
        &[
            ("monster", V::I(1)),
            ("slot", V::I(0)),
            ("item", V::I(40)),
            ("pct", V::I(15)),
        ],
    )
    .await;
    w.insert(
        "monster_spells",
        &[
            ("monster", V::I(1)),
            ("slot", V::I(0)),
            ("spell", V::I(7)),
            ("pct", V::I(50)),
            ("level", V::I(3)),
        ],
    )
    .await;
    sqlx_update(&w, "UPDATE monsters SET weapon = 40, alignment = 2, cash_gold = 3, desc0 = 'A mutant rat.' WHERE number = 1").await;
    for who in ["1", "giant rat", "GIANT R"] {
        let out = w.ok(&["monster", "display", who]).await;
        let r = rows(&out);
        let get = |k: &str| -> Vec<String> {
            r.iter()
                .filter(|c| c[0] == k)
                .map(|c| c[1].clone())
                .collect()
        };
        assert_eq!(get("Name"), ["giant rat"], "{who}");
        assert_eq!(get("XP"), ["9"]);
        assert_eq!(get("Type"), ["Group 1"]);
        assert_eq!(get("Alignment"), ["Chaotic Evil"]);
        assert_eq!(get("Weapon"), ["rusty dagger (40)"]);
        assert_eq!(get("Most cash"), ["3.00g"]);
        assert_eq!(
            get("Attack"),
            [
                "hit 2-10, accuracy 10, energy 1000, up to 80%",
                "spell poison bite (7), cast 30% at level 5, up to 100%"
            ]
        );
        assert_eq!(get("Carries"), ["rusty dagger (40), 15%"]);
        assert_eq!(get("Casts"), ["poison bite (7) at level 3, up to 50%"]);
        assert_eq!(get("Description"), ["A mutant rat."]);
    }
    let out = w.ok(&["mon", "disp", "2"]).await;
    assert!(
        out.contains("giant rattlesnake") && !out.contains("Attack"),
        "{out}"
    );
}

async fn sqlx_update(w: &World, sql: &str) {
    sqlx::query(sqlx::AssertSqlSafe(sql.to_string()))
        .execute(&w.db.pool())
        .await
        .unwrap();
}

#[tokio::test]
async fn location_lists_the_lairs_that_can_make_it() {
    let w = bestiary().await;
    // the rat's group (6), its index (1) inside the range
    lair(
        &w,
        1,
        552,
        "Sewer Tunnel",
        &[
            ("mongroup", V::I(6)),
            ("minlevel", V::I(1)),
            ("maxlevel", V::I(3)),
        ],
    )
    .await;
    // any group
    lair(
        &w,
        1,
        600,
        "Sewer Pit",
        &[("mongroup", V::I(-1)), ("maxlevel", V::I(1))],
    )
    .await;
    // names the rat as its own monster
    lair(&w, 2, 5, "Rat Nest", &[("genmonster", V::I(1))]).await;
    // not for the rat: another group, the range above it, names another monster, a
    // range ending at 0 (makes nothing), and not a lair
    lair(
        &w,
        1,
        700,
        "Orc Camp",
        &[("mongroup", V::I(7)), ("maxlevel", V::I(9))],
    )
    .await;
    lair(
        &w,
        1,
        701,
        "Deep Sewer",
        &[
            ("mongroup", V::I(6)),
            ("minlevel", V::I(2)),
            ("maxlevel", V::I(9)),
        ],
    )
    .await;
    lair(
        &w,
        1,
        702,
        "Snake Pit",
        &[
            ("genmonster", V::I(2)),
            ("mongroup", V::I(6)),
            ("maxlevel", V::I(9)),
        ],
    )
    .await;
    lair(&w, 1, 703, "Empty Lair", &[("mongroup", V::I(6))]).await;
    lair(
        &w,
        1,
        704,
        "Sewer Walk",
        &[
            ("room_type", V::I(0)),
            ("mongroup", V::I(6)),
            ("maxlevel", V::I(9)),
        ],
    )
    .await;
    let out = w.ok(&["monster", "location", "giant rat"]).await;
    assert_eq!(
        rows(&out),
        [
            ["1", "552", "Sewer Tunnel"],
            ["1", "600", "Sewer Pit"],
            ["2", "5", "Rat Nest"]
        ]
    );
    // the any-group lair too
    let out = w.ok(&["mon", "loc", "Rat_King"]).await;
    assert_eq!(
        rows(&out),
        [["1", "600", "Sewer Pit"], ["1", "700", "Orc Camp"]]
    );
}

#[tokio::test]
async fn a_lair_whose_range_ends_at_0_makes_nothing() {
    let w = bestiary().await;
    monster(&w, 4, "wisp", &[("montype", V::I(6))]).await;
    lair(&w, 1, 703, "Empty Lair", &[("mongroup", V::I(6))]).await;
    lair(
        &w,
        1,
        704,
        "Bog",
        &[("mongroup", V::I(6)), ("maxlevel", V::I(2))],
    )
    .await;
    assert_eq!(
        rows(&w.ok(&["mon", "loc", "wisp"]).await),
        [["1", "704", "Bog"]]
    );
}

#[tokio::test]
async fn a_monster_with_no_lairs_says_so() {
    let w = bestiary().await;
    assert_eq!(
        w.ok(&["mon", "loc", "2"]).await,
        "giant rattlesnake (2) has no lairs."
    );
}

#[tokio::test]
async fn an_unknown_monster_is_an_error() {
    let w = bestiary().await;
    assert_eq!(w.err(&["mon", "disp", "dragon"]).await, "no monster dragon");
    assert_eq!(w.err(&["mon", "loc", "99"]).await, "no monster 99");
}
