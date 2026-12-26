//! The Packs tab: `/api/packs`, the installed script packs, and `/api/edit/packs/{name}`, only
//! with `smt serve --edit`, which changes a pack's `pack.toml` ([`crate::pack_files`]).
//!
//! The server reads its scripts at start, so a change doesn't need it stopped: it takes effect
//! when the scripts are next read.

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use serde::Deserialize;
use serde_json::json;

use super::edit::{allowed, failed, from_the_page, refused};
use super::{App, Shared, ok};
use crate::{Error, Result, pack_files};

/// The scripts folder, or that there's none.
fn scripts(app: &App) -> Result<&std::path::Path> {
    app.scripts.as_deref().ok_or_else(|| {
        Error::NotFound("smt serve wasn't given a scripts folder: start it with --scripts".into())
    })
}

/// `GET /api/packs`. No scripts folder is no packs; the page says which it is.
pub async fn list(State(a): State<Shared>) -> Response {
    match a.scripts.as_deref().map(pack_files::list) {
        None => ok(json!([])),
        Some(Ok(v)) => ok(v),
        Some(Err(e)) => failed(&e),
    }
}

/// `GET /api/packs/{name}`.
pub async fn pack(State(a): State<Shared>, Path(name): Path<String>) -> Response {
    match scripts(&a).and_then(|dir| pack_files::pack(dir, &name)) {
        Ok(v) => ok(v),
        Err(e) => failed(&e),
    }
}

/// The body of a change: the text the form was filled from, and what it says now.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Change {
    was: String,
    now: String,
}

/// `POST /api/edit/packs/{name}`. After a change the website database is built again, with
/// the packs as they are now; `stale` says why it couldn't be.
pub async fn save(
    State(a): State<Shared>,
    Path(name): Path<String>,
    headers: HeaderMap,
    body: std::result::Result<axum::Json<Change>, axum::extract::rejection::JsonRejection>,
) -> Response {
    if let Err(r) = allowed(&a).and_then(|_| from_the_page(&headers)) {
        return r;
    }
    let axum::Json(c) = match body {
        Ok(c) => c,
        Err(e) => return refused(StatusCode::BAD_REQUEST, e.body_text()),
    };
    match scripts(&a).and_then(|dir| pack_files::save(dir, &name, &c.was, &c.now)) {
        Ok(mut v) => {
            v["stale"] = json!(a.reload().await.err().map(|e| e.to_string()));
            ok(v)
        }
        Err(e) => failed(&e),
    }
}
