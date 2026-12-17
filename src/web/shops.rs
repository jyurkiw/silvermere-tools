//! The Shops tab: each shop's rooms, what it sells and what it buys.
//!
//! The server's rules (silvermere-engine's `commands::shop` and `shops`):
//!
//! - A shop buys (SELL, APPRAISE) any item one of its slots lists, at `sell_price` (cost
//!   times Charm/2 + 25 percent), whatever its stock. A gang shop buys nothing.
//! - It sells (BUY) from a slot with copies on the shelf, at `buy_price` (cost plus the
//!   markup, then Charm).
//! - A copy sold to the shop goes on the shelf only while the slot is under its ceiling
//!   (`maxqty`). A slot with ceiling 0 never holds stock: the shop buys the item and never
//!   sells it.
//! - Restocking: a slot under its ceiling gains `regennum` copies on a 1-99 roll under
//!   `regenpct`, never past the ceiling, every `regentime` minutes, or with `regentime` 0
//!   once at start-up and at the daily cleanup.
//!
//! Gang shops (type 11) are left out for now: their slots hold players' wares, priced by
//! the gang.

use std::collections::{BTreeSet, HashMap};

use serde_json::{Value, json};
use silvermere_rules::economy::{buy_price, sell_price};
use silvermere_types::enums::Currency;
use silvermere_types::names::SHOP_TYPES;

use super::raw::R;
use super::world::World;
use crate::items::CHARM;
use crate::lookup::named;
use crate::wealth::summary;

const SHOP_GANG: i64 = 11;
const SHOP_TRAINING: i64 = 8;

fn currency(r: R<'_>) -> Currency {
    Currency::from_code(u16::try_from(r.i("currency").max(0)).unwrap_or(5))
}

fn cost_u16(r: R<'_>) -> u16 {
    u16::try_from(r.i("cost").max(0)).unwrap_or(u16::MAX)
}

/// How a slot restocks, in words.
fn restock(si: R<'_>) -> String {
    let (max, time, n, pct) = (
        si.i("maxqty"),
        si.i("regentime"),
        si.i("regennum"),
        si.i("regenpct"),
    );
    if max <= 0 {
        return "never: only buys it".into();
    }
    if pct <= 0 || n <= 0 {
        return "never restocks".into();
    }
    let when = if time == 0 {
        "at start-up and the daily cleanup".to_string()
    } else if time == 1 {
        "every minute".to_string()
    } else {
        format!("every {time} minutes")
    };
    let pct = pct.min(99);
    format!("{when}: {pct}% chance of +{n}")
}

impl World {
    /// The maps a shop's rooms are on.
    fn shop_maps(&self, shop: i64) -> BTreeSet<i64> {
        self.xref
            .shop_rooms
            .get(&shop)
            .into_iter()
            .flatten()
            .map(|k| k.0)
            .collect()
    }

    /// `GET /api/shops`: every shop but the gang shops; `map` keeps those with a room on
    /// that map, `type` one shop type, `q` a name.
    pub fn shop_list(&self, q: &HashMap<String, String>) -> Value {
        let num = |k: &str| q.get(k).and_then(|t| t.trim().parse::<i64>().ok());
        let (map, ty) = (num("map"), num("type"));
        let pat = q.get("q").map(String::as_str);
        self.shops
            .iter()
            .filter(|s| s.i("shop_type") != SHOP_GANG)
            .filter(|s| ty.is_none_or(|t| s.i("shop_type") == t))
            .filter(|s| {
                let name = s.s("name").to_lowercase();
                pat.is_none_or(|p| p.trim().is_empty() || name.contains(&p.trim().to_lowercase()))
            })
            .filter_map(|s| {
                let n = s.i("number");
                let maps = self.shop_maps(n);
                if map.is_some_and(|m| !maps.contains(&m)) {
                    return None;
                }
                let slots = self.shop_items_of.get(&n).map_or(&[][..], Vec::as_slice);
                let listed = slots
                    .iter()
                    .filter(|&&i| self.shop_items.row(i).i("item") != 0);
                let sells = listed
                    .clone()
                    .filter(|&&i| self.shop_items.row(i).i("maxqty") > 0)
                    .count();
                let rooms = self.xref.shop_rooms.get(&n);
                Some(json!({
                    "id": n,
                    "name": s.s("name"),
                    "type": named(SHOP_TYPES, s.i("shop_type")),
                    "markup": s.i("markup"),
                    "maps": maps.iter().map(i64::to_string).collect::<Vec<_>>().join(", "),
                    "room": rooms.and_then(|r| r.first()).map(|&k| self.room_link(k)),
                    "rooms": rooms.map_or(0, Vec::len),
                    "sells": sells,
                    "buys": listed.count(),
                }))
            })
            .collect()
    }

    /// `GET /api/shops/{n}`.
    pub fn shop(&self, n: i64) -> Option<Value> {
        let s = self.shops.row(*self.shop_ix.get(&n)?);
        let ty = s.i("shop_type");
        let gang = ty == SHOP_GANG;
        let markup = u16::try_from(s.i("markup").max(0)).unwrap_or(u16::MAX);
        let mut sells = Vec::new();
        let mut buys = Vec::new();
        for &i in self.shop_items_of.get(&n).into_iter().flatten() {
            let si = self.shop_items.row(i);
            let item = si.i("item");
            if item == 0 || gang {
                continue;
            }
            let it = self.item_ix.get(&item).map(|&r| self.items.row(r));
            let link = self.item_link(item);
            let pays = it.map(|r| summary(i128::from(sell_price(cost_u16(r), currency(r), CHARM))));
            let max = si.i("maxqty");
            buys.push(json!({
                "item": link,
                "pays": pays,
                "only_buys": max <= 0,
            }));
            if max > 0 {
                let price = it.map(|r| {
                    summary(i128::from(buy_price(
                        cost_u16(r),
                        currency(r),
                        markup,
                        CHARM,
                    )))
                });
                sells.push(json!({
                    "slot": si.i("slot"),
                    "item": link,
                        "price": price,
                    "max": max,
                    "stock": self.stock.get(&(n, si.i("slot"))),
                    "restock": restock(si),
                }));
            }
        }
        let rooms: Vec<Value> = self
            .xref
            .shop_rooms
            .get(&n)
            .into_iter()
            .flatten()
            .map(|&k| self.room_link(k))
            .collect();
        let desc: Vec<&str> = ["desc0", "desc1", "desc2"]
            .iter()
            .map(|c| s.s(c))
            .filter(|t| !t.trim().is_empty())
            .collect();
        Some(json!({
            "id": n,
            "name": s.s("name"),
            "type": named(SHOP_TYPES, ty),
            "gang": gang,
            "markup": s.i("markup"),
            "description": desc,
            "training": (ty == SHOP_TRAINING).then(|| json!({
                "min": s.i("minlevel"),
                "max": s.i("maxlevel"),
                "class": (s.i("trainclass") != 0).then(|| self.class_link(s.i("trainclass"))),
            })),
            "rooms": rooms,
            "maps": self.shop_maps(n).into_iter().collect::<Vec<_>>(),
            "sells": sells,
            "buys": buys,
            "raw": s.raw(),
        }))
    }
}
