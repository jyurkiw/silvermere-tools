//! Changing a character from the page: `/api/edit/characters/{id}`, only with
//! `smt serve --edit`.
//!
//! These read and write the game's own database, not the website's. A change takes the
//! server's lock ([`crate::edit::lock`]), so it's refused while the server runs; after one
//! the website database is built again, so the page shows it.

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{App, Shared, World, ok};
use crate::db::Db;
use crate::edit::{self, MAX_LEVEL, Money};
use crate::inventory::{self, Thing};
use crate::progression::exp_for_level;
use crate::{Error, Result};

/// The most copies given at once: a full pack.
const MOST: u32 = 100;

pub(super) fn refused(status: StatusCode, why: impl ToString) -> Response {
    (status, axum::Json(json!({"error": why.to_string()}))).into_response()
}

pub(super) fn failed(e: &Error) -> Response {
    let status = match e {
        Error::NotFound(_) => StatusCode::NOT_FOUND,
        Error::Invalid(_) => StatusCode::BAD_REQUEST,
        Error::Running(_) | Error::Changed(_) => StatusCode::CONFLICT,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    };
    refused(status, e)
}

/// The game database's URL, or why the page may not change it.
pub(super) fn allowed(app: &App) -> std::result::Result<String, Response> {
    app.edit.clone().ok_or_else(|| {
        refused(
            StatusCode::FORBIDDEN,
            "this page only shows the world: start it with smt serve --edit to change it",
        )
    })
}

/// A change must say it comes from the page itself. (The router refuses another site's
/// `Origin`; here a missing one is refused too.)
pub(super) fn from_the_page(headers: &HeaderMap) -> std::result::Result<(), Response> {
    if headers.contains_key(header::ORIGIN) {
        Ok(())
    } else {
        Err(refused(StatusCode::FORBIDDEN, "no Origin with the change"))
    }
}

/// `GET /api/edit/characters/{id}`: the money and level as they are in the game's database now,
/// the experience each level needs, and which database that is.
pub async fn form(State(a): State<Shared>, Path(id): Path<i64>) -> Response {
    let url = match allowed(&a) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let read = async {
        let db = Db::open(&url).await?;
        let read = async { Ok((edit::money(&db, id).await?, edit::standing(&db, id).await?)) };
        let read = read.await;
        db.close().await;
        read
    };
    match read.await {
        Ok((m, s)) => ok(json!({
            "database": a.source,
            "standing": s,
            // what levels 1, 2, ... need; null for a class or race the world doesn't have
            "levels": a.world().exp_modifier(s.class, s.race).ok().map(|by| {
                (1..=i64::from(MAX_LEVEL)).map(|l| exp_for_level(l, by)).collect::<Vec<_>>()
            }),
            "money": m,
            "banks": m.books.iter().map(|b| a.world().shop_link(b.bank)).collect::<Vec<Value>>(),
        })),
        Err(e) => failed(&e),
    }
}

/// Runs `change` on the game's database under the server's lock.
async fn under_lock<F, Fut>(url: &str, change: F) -> Result<String>
where
    F: FnOnce(Db) -> Fut,
    Fut: Future<Output = (Db, Result<String>)>,
{
    let guard = edit::lock(url).await?;
    let done = match Db::open(url).await {
        Ok(db) => {
            let (db, done) = change(db).await;
            db.close().await;
            done
        }
        Err(e) => Err(e),
    };
    guard.release().await;
    done
}

/// What a change came to. The page's world is read again after one that was made; `stale`
/// says why it couldn't be.
async fn answer(app: &Shared, done: Result<String>) -> Response {
    match done {
        Ok(said) => {
            let stale = app.reload().await.err().map(|e| e.to_string());
            ok(json!({"done": said, "stale": stale}))
        }
        Err(e) => failed(&e),
    }
}

/// The body of a money change: what the form was filled from, and what it says now.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MoneyChange {
    was: Money,
    now: Money,
}

/// `POST /api/edit/characters/{id}/money`.
pub async fn money(
    State(a): State<Shared>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    body: std::result::Result<axum::Json<MoneyChange>, axum::extract::rejection::JsonRejection>,
) -> Response {
    let url = match allowed(&a).and_then(|u| from_the_page(&headers).map(|()| u)) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let c = match body {
        Ok(b) => b.0,
        Err(e) => return refused(StatusCode::BAD_REQUEST, e.body_text()),
    };
    let done = under_lock(&url, |db| async move {
        let done = edit::set_money(&db, id, &c.was, &c.now).await;
        (db, done)
    })
    .await;
    answer(&a, done).await
}

/// The body of a level change: what the form was filled from, and what it says now.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LevelChange {
    was: u16,
    now: u16,
}

/// `POST /api/edit/characters/{id}/level`.
pub async fn level(
    State(a): State<Shared>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    body: std::result::Result<axum::Json<LevelChange>, axum::extract::rejection::JsonRejection>,
) -> Response {
    let url = match allowed(&a).and_then(|u| from_the_page(&headers).map(|()| u)) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let c = match body {
        Ok(b) => b.0,
        Err(e) => return refused(StatusCode::BAD_REQUEST, e.body_text()),
    };
    let world = a.world();
    let done = under_lock(&url, |db| async move {
        let by = |class, race| world.exp_modifier(class, race);
        let done = edit::set_level(&db, id, c.was, c.now, by).await;
        (db, done)
    })
    .await;
    answer(&a, done).await
}

/// The body of a gift.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Gift {
    item: i64,
    count: u32,
}

/// `POST /api/edit/characters/{id}/give`.
pub async fn give(
    State(a): State<Shared>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    body: std::result::Result<axum::Json<Gift>, axum::extract::rejection::JsonRejection>,
) -> Response {
    let url = match allowed(&a).and_then(|u| from_the_page(&headers).map(|()| u)) {
        Ok(u) => u,
        Err(r) => return r,
    };
    let g = match body {
        Ok(b) => b.0,
        Err(e) => return refused(StatusCode::BAD_REQUEST, e.body_text()),
    };
    if !(1..=MOST).contains(&g.count) {
        return refused(StatusCode::BAD_REQUEST, format!("give 1 to {MOST} of it"));
    }
    let thing = match a.world().thing(g.item) {
        Ok(t) => t,
        Err(e) => return failed(&e),
    };
    let done = under_lock(&url, |db| async move {
        let done = inventory::give(&db, &thing, id, g.count).await;
        (db, done)
    })
    .await;
    answer(&a, done).await
}

impl World {
    /// The experience percentage of a class and race, as the packs leave them.
    fn exp_modifier(&self, class: i64, race: i64) -> Result<i64> {
        let no = |what: &str, n: i64| Error::Invalid(format!("there is no {what} {n}"));
        let c = self
            .class_ix
            .get(&class)
            .ok_or_else(|| no("class", class))?;
        let r = self.race_ix.get(&race).ok_or_else(|| no("race", race))?;
        Ok(self.classes.row(*c).i("exp") + self.races.row(*r).i("exp"))
    }

    /// Item `n` as the packs leave it, to give to somebody. A pack's own item is refused while
    /// the packs' numbers aren't settled: the number could come to mean another item.
    fn thing(&self, n: i64) -> Result<Thing> {
        let r = self
            .item_ix
            .get(&n)
            .map(|&i| self.items.row(i))
            .ok_or_else(|| Error::NotFound(format!("no item {n}")))?;
        let settled = self.build.iter().all(|b| b.i("new_names") == 0);
        let packs_own = self
            .web_origins
            .iter()
            .any(|o| o.i("new") != 0 && o.s("kind") == "item" && o.s("key") == n.to_string());
        if packs_own && !settled {
            return Err(Error::Invalid(format!(
                "{} is a pack's, and its number isn't settled yet: start the server once with \
                 the packs, stop it, and press Reload",
                r.s("name")
            )));
        }
        Ok(Thing {
            number: n,
            name: r.s("name").to_string(),
            item_type: r.i("item_type"),
            weight: r.i("weight"),
            charges: r.i("charges"),
            limit: r.i("limit_copies"),
        })
    }
}
