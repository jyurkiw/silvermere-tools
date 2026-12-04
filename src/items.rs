//! `smt item search|categories|list`.

use silvermere_rules::economy::{buy_price, sell_price};
use silvermere_types::enums::Currency;
use sqlx::any::AnyRow;

use crate::db::{Arg, Db, int, text};
use crate::lookup::like;
use crate::wealth::summary;
use crate::{Error, Result, table};

/// The item categories, by item type code. (The game's own list of type names has a stray
/// "Shield" at 2 that shifts every later name; these are the types themselves.)
pub const CATEGORIES: &[&str] = &[
    "Armour",
    "Weapon",
    "Projectile",
    "Special",
    "Food",
    "Drink",
    "Light",
    "Key",
    "Container",
    "Scroll",
    "General",
];

/// The Charm the prices are worked out for: at 50 a shop sells at its markup exactly and
/// pays half the item's cost.
pub const CHARM: u16 = 50;

/// The room type of a Shop.
const ROOM_SHOP: i64 = 1;

/// The price in copper of `cost` in currency `currency`, through `f`.
fn price(r: &AnyRow, f: impl Fn(u16, Currency) -> u64) -> Result<u64> {
    let cost = u16::try_from(int(r, "cost")?.max(0)).unwrap_or(u16::MAX);
    let currency = Currency::from_code(u16::try_from(int(r, "currency")?.max(0)).unwrap_or(5));
    Ok(f(cost, currency))
}

/// The shops selling item `n` and where they stand: one line per shop room, and the price
/// there.
async fn vendors(db: &Db, item: &AnyRow) -> Result<(Vec<String>, Vec<String>)> {
    let shops = db
        .rows(
            "SELECT DISTINCT s.number, s.name, s.markup FROM shop_items si \
             JOIN shops s ON s.number = si.shop WHERE si.item = $1 ORDER BY s.number",
            &[Arg::Int(int(item, "number")?)],
        )
        .await?;
    let (mut places, mut prices) = (Vec::new(), Vec::new());
    for s in &shops {
        let markup = u16::try_from(int(s, "markup")?.max(0)).unwrap_or(u16::MAX);
        let buy = summary(i128::from(price(item, |c, cur| {
            buy_price(c, cur, markup, CHARM)
        })?));
        let rooms = db
            .rows(
                "SELECT map, room FROM rooms WHERE room_type = $1 AND shopnum = $2 \
                 ORDER BY map, room",
                &[Arg::Int(ROOM_SHOP), Arg::Int(int(s, "number")?)],
            )
            .await?;
        let name = text(s, "name")?;
        if rooms.is_empty() {
            places.push(format!("{name} (no room)"));
            prices.push(buy.clone());
        }
        for r in &rooms {
            places.push(format!("{name}, {}/{}", int(r, "map")?, int(r, "room")?));
            prices.push(buy.clone());
        }
    }
    Ok((places, prices))
}

/// `smt item search <pattern>`: ID, name, where it's sold, the buying and selling prices,
/// the copies allowed and the copies in play.
pub async fn search(db: &Db, pattern: &str) -> Result<String> {
    let rows = db
        .rows(
            "SELECT number, name, cost, currency, limit_copies, active FROM items \
             WHERE lower(name) LIKE lower($1) ESCAPE '\\' ORDER BY number",
            &[like(pattern).into()],
        )
        .await?;
    let mut out = Vec::new();
    for r in &rows {
        let (places, prices) = vendors(db, r).await?;
        let sell = summary(i128::from(price(r, |c, cur| sell_price(c, cur, CHARM))?));
        let dash = |v: Vec<String>| {
            if v.is_empty() {
                "-".into()
            } else {
                v.join("\n")
            }
        };
        out.push(vec![
            int(r, "number")?.to_string(),
            text(r, "name")?,
            dash(places),
            dash(prices),
            sell,
            int(r, "limit_copies")?.to_string(),
            int(r, "active")?.to_string(),
        ]);
    }
    Ok(table::render(
        &["ID", "Name", "Sold at", "Buy", "Sell", "Limit", "Active"],
        out,
    ))
}

/// `smt item categories`: the item types and how many items each has.
pub async fn categories(db: &Db) -> Result<String> {
    let rows = db
        .rows(
            "SELECT item_type, COUNT(*) AS n FROM items GROUP BY item_type ORDER BY item_type",
            &[],
        )
        .await?;
    let mut counts = std::collections::BTreeMap::new();
    for r in &rows {
        counts.insert(int(r, "item_type")?, int(r, "n")?);
    }
    let mut out = Vec::new();
    for (code, name) in CATEGORIES.iter().enumerate() {
        let code = code as i64;
        out.push(vec![
            code.to_string(),
            (*name).to_string(),
            counts.remove(&code).unwrap_or(0).to_string(),
        ]);
    }
    // types the game doesn't name
    for (code, n) in counts {
        out.push(vec![code.to_string(), "?".into(), n.to_string()]);
    }
    Ok(table::render(&["ID", "Category", "Items"], out))
}

/// The category `which` names: its number, or its name or the start of one.
pub fn category(which: &str) -> Result<i64> {
    if let Ok(n) = which.parse::<i64>() {
        return if (0..CATEGORIES.len() as i64).contains(&n) {
            Ok(n)
        } else {
            Err(Error::NotFound(format!("no category {which}")))
        };
    }
    let w = which.to_lowercase();
    CATEGORIES
        .iter()
        .position(|c| c.to_lowercase() == w)
        .or_else(|| {
            CATEGORIES
                .iter()
                .position(|c| c.to_lowercase().starts_with(&w))
        })
        .map(|i| i as i64)
        .ok_or_else(|| Error::NotFound(format!("no category {which}")))
}

/// `smt item list <category> [pattern]`: the items of a category, by ID and name.
pub async fn list(db: &Db, which: &str, pattern: Option<&str>) -> Result<String> {
    let code = category(which)?;
    let rows = db
        .rows(
            "SELECT number, name FROM items WHERE item_type = $1 \
             AND lower(name) LIKE lower($2) ESCAPE '\\' ORDER BY number",
            &[Arg::Int(code), like(pattern.unwrap_or("*")).into()],
        )
        .await?;
    let mut out = Vec::new();
    for r in &rows {
        out.push(vec![int(r, "number")?.to_string(), text(r, "name")?]);
    }
    Ok(table::render(&["ID", "Name"], out))
}

#[cfg(test)]
mod tests {
    use super::category;

    #[test]
    fn categories_by_number_or_name() {
        assert_eq!(category("1").unwrap(), 1);
        assert_eq!(category("weapon").unwrap(), 1);
        assert_eq!(category("Sc").unwrap(), 9);
        assert_eq!(category("10").unwrap(), 10);
        // a whole name before a partial one, else the first
        assert_eq!(category("s").unwrap(), 3);
        assert!(category("11").is_err());
        assert!(category("-1").is_err());
        assert!(category("shield").is_err());
    }
}
