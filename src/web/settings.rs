//! The Settings tab: `/api/edit/settings`, only with `smt serve --edit`.
//!
//! It reads and writes smt's own configuration file ([`crate::settings`]), never the game
//! server's. The game's database isn't touched, so the server's lock isn't needed. This run
//! goes on with the settings it started with.

use std::collections::BTreeMap;

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use serde::Deserialize;
use serde_json::Value;

use super::edit::{allowed, failed, from_the_page, refused};
use super::{App, Shared, ok};
use crate::settings::Settings;

/// The configuration file, or why the page may not change it.
fn settings(app: &App) -> std::result::Result<&Settings, Response> {
    allowed(app)?;
    app.settings.get().ok_or_else(|| {
        refused(
            StatusCode::FORBIDDEN,
            "this page wasn't given a configuration file to change",
        )
    })
}

/// `GET /api/edit/settings`: the file as it is now, without the password.
pub async fn form(State(a): State<Shared>) -> Response {
    match settings(&a).map(Settings::form) {
        Ok(Ok(f)) => ok(f),
        Ok(Err(e)) => failed(&e),
        Err(r) => r,
    }
}

/// The body of a change. (No `Debug`: it may hold a password.)
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Change {
    /// The version of the file the form was filled from.
    version: String,
    /// The settings that change; null takes one out of the file.
    changes: BTreeMap<String, Value>,
}

/// `POST /api/edit/settings`.
pub async fn save(
    State(a): State<Shared>,
    headers: HeaderMap,
    body: std::result::Result<axum::Json<Change>, axum::extract::rejection::JsonRejection>,
) -> Response {
    let s = match settings(&a).and_then(|s| from_the_page(&headers).map(|()| s)) {
        Ok(s) => s,
        Err(r) => return r,
    };
    // the reason could quote what was sent
    let Ok(axum::Json(c)) = body else {
        return refused(
            StatusCode::BAD_REQUEST,
            "a change is JSON with a version and the changes, and nothing else",
        );
    };
    match s.save(&c.version, &c.changes) {
        Ok(v) => ok(v),
        Err(e) => failed(&e),
    }
}
