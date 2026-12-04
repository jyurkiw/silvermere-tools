//! `smt item search|categories|list`.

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

async fn item(w: &World, n: i64, name: &'static str, ty: i64, cost: i64, currency: i64) {
    w.insert(
        "items",
        &[
            ("number", V::I(n)),
            ("name", V::T(name)),
            ("item_type", V::I(ty)),
            ("cost", V::I(cost)),
            ("currency", V::I(currency)),
        ],
    )
    .await;
}

async fn shop(w: &World, n: i64, name: &'static str, markup: i64, items: &[i64]) {
    w.insert(
        "shops",
        &[
            ("number", V::I(n)),
            ("name", V::T(name)),
            ("markup", V::I(markup)),
        ],
    )
    .await;
    for (slot, it) in items.iter().enumerate() {
        w.insert(
            "shop_items",
            &[
                ("shop", V::I(n)),
                ("slot", V::I(slot as i64)),
                ("item", V::I(*it)),
            ],
        )
        .await;
    }
}

async fn room(w: &World, map: i64, room: i64, ty: i64, shopnum: i64) {
    w.insert(
        "rooms",
        &[
            ("map", V::I(map)),
            ("room", V::I(room)),
            ("name", V::T("A Room")),
            ("room_type", V::I(ty)),
            ("shopnum", V::I(shopnum)),
        ],
    )
    .await;
}

async fn armoury() -> World {
    let w = world().await;
    item(&w, 65, "broadsword", 1, 13, 2).await;
    item(&w, 66, "golden broadsword", 1, 200, 3).await;
    item(&w, 67, "dagger", 1, 7, 1).await;
    item(&w, 300, "scroll of mana storm", 9, 10, 0).await;
    item(&w, 301, "bread", 4, 1, 0).await;
    // the broadsword in two slots
    shop(&w, 5, "Sword Shop", 100, &[65, 66, 65]).await;
    shop(&w, 77, "Weapon Shop", 200, &[65]).await;
    shop(&w, 80, "Closed Shop", 50, &[67]).await;
    room(&w, 1, 355, 1, 5).await;
    room(&w, 2, 2562, 1, 77).await;
    room(&w, 2, 2563, 1, 77).await;
    // a room naming the shop that isn't a shop room
    room(&w, 3, 1, 0, 5).await;
    w
}

#[tokio::test]
async fn search_shows_where_its_sold_and_the_prices() {
    let w = armoury().await;
    w.insert(
        "items",
        &[
            ("number", V::I(68)),
            ("name", V::T("rune sword")),
            ("limit_copies", V::I(3)),
            ("active", V::I(2)),
        ],
    )
    .await;
    let out = w.ok(&["item", "search", "sword"]).await;
    // a cell spread over lines continues on rows of its own
    let r = rows(&out);
    assert_eq!(
        r[0],
        [
            "65",
            "broadsword",
            "Sword Shop, 1/355",
            "26.00g",
            "6.50g",
            "0",
            "0"
        ]
    );
    assert_eq!(r[1], ["", "", "Weapon Shop, 2/2562", "39.00g", "", "", ""]);
    assert_eq!(r[2], ["", "", "Weapon Shop, 2/2563", "39.00g", "", "", ""]);
    assert_eq!(
        r[3],
        [
            "66",
            "golden broadsword",
            "Sword Shop, 1/355",
            "4.00r",
            "1.00r",
            "0",
            "0"
        ]
    );
    assert_eq!(r[4], ["68", "rune sword", "-", "-", "0c", "3", "2"]);
    assert_eq!(r.len(), 5);
}

#[tokio::test]
async fn a_shop_with_no_room_still_shows() {
    let w = armoury().await;
    let out = w.ok(&["item", "search", "dagger"]).await;
    // 7 silver, a 50% markup: 10.5 silver
    assert_eq!(
        rows(&out),
        [[
            "67",
            "dagger",
            "Closed Shop (no room)",
            "1.05g",
            "3.5s",
            "0",
            "0"
        ]]
    );
}

#[tokio::test]
async fn categories_count_their_items() {
    let w = armoury().await;
    item(&w, 999, "oddity", 14, 0, 0).await;
    let r = rows(&w.ok(&["item", "categories"]).await);
    assert_eq!(r.len(), 12);
    assert_eq!(r[0], ["0", "Armour", "0"]);
    assert_eq!(r[1], ["1", "Weapon", "3"]);
    assert_eq!(r[2], ["2", "Projectile", "0"]);
    assert_eq!(r[4], ["4", "Food", "1"]);
    assert_eq!(r[9], ["9", "Scroll", "1"]);
    assert_eq!(r[10], ["10", "General", "0"]);
    assert_eq!(r[11], ["14", "?", "1"]);
}

#[tokio::test]
async fn list_a_category_by_name_or_number() {
    let w = armoury().await;
    let names =
        |out: String| -> Vec<String> { rows(&out).into_iter().map(|r| r[1].clone()).collect() };
    let all = ["broadsword", "golden broadsword", "dagger"];
    assert_eq!(names(w.ok(&["items", "list", "weapon"]).await), all);
    assert_eq!(names(w.ok(&["items", "list", "1"]).await), all);
    assert_eq!(names(w.ok(&["item", "list", "WEA"]).await), all);
    assert_eq!(
        names(w.ok(&["item", "list", "scroll"]).await),
        ["scroll of mana storm"]
    );
    assert_eq!(
        names(w.ok(&["items", "list", "weapon", "broad"]).await),
        ["broadsword", "golden broadsword"]
    );
    assert_eq!(
        names(w.ok(&["items", "list", "weapon", "*sword"]).await),
        ["broadsword", "golden broadsword"]
    );
    assert_eq!(
        names(w.ok(&["items", "list", "weapon", "b*"]).await),
        ["broadsword"]
    );
    assert!(names(w.ok(&["items", "list", "armour"]).await).is_empty());
    assert_eq!(
        w.err(&["items", "list", "shield"]).await,
        "no category shield"
    );
}
