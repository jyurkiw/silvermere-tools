//! `smt serve`: the world in a browser.
//!
//! One axum router: the page itself (HTML, CSS and JS built into the binary) at `/`, and
//! a JSON API at `/api`, read-only but for `/api/edit` ([`edit`], [`packs`] and [`settings`], only with `--edit`). Everything is served from a [`World`] snapshot read from
//! the website database ([`crate::webdb`]), never the live one. At start, and on
//! `POST /api/reload` (the page's reload button) or every `--reload <secs>`, the website
//! database is built again from scratch (the live database and the packs) and read; the new
//! snapshot is swapped in, so the page keeps working while it builds.
//!
//! The design is `designs/web-frontend-design.md`.

pub mod ansi;
pub mod characters;
pub mod edit;
pub mod exits;
pub mod gangs;
pub mod help;
pub mod map;
pub mod mudset;
pub mod packs;
pub mod raw;
pub mod settings;
pub mod shops;
pub mod views;
pub mod world;

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock, RwLock};

use axum::Router;
use axum::extract::{Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use serde_json::{Value, json};

use crate::db::Db;
use crate::settings::Settings;
use crate::{Error, Result};
pub use world::World;

/// Where `smt serve` listens unless told otherwise: this machine only.
pub const DEFAULT_LISTEN: &str = "127.0.0.1:8470";

/// Where it listens with `--in-container` unless told otherwise: the container's port, which
/// Docker passes on.
pub const CONTAINER_LISTEN: &str = "0.0.0.0:8470";

/// How to serve.
#[derive(Debug, Clone)]
pub struct Options {
    /// The address and port to listen on.
    pub listen: SocketAddr,
    /// The port is a container's, published to this machine alone (`--in-container`): the
    /// page answers only to this machine's names, and may be an editing one.
    pub in_container: bool,
    /// The MudPlay set the Rooms tab reads, if any.
    pub set: Option<PathBuf>,
    /// Read the world again this often, in seconds.
    pub reload: Option<u64>,
    /// The server's assets folder, for the help.
    pub assets: Option<PathBuf>,
    /// The server's scripts folder, whose packs are run into the website database.
    pub scripts: Option<PathBuf>,
    /// Where the website database is built.
    pub target: crate::webdb::Target,
    /// The game database's URL, when the page may change it (`--edit`).
    pub edit: Option<String>,
    /// smt's own configuration file, when the page may change it (`--edit`).
    pub settings: Option<Settings>,
}

/// What the handlers share.
pub struct App {
    target: crate::webdb::Target,
    scripts: Option<PathBuf>,
    source: String,
    set: Option<PathBuf>,
    assets: Option<PathBuf>,
    world: RwLock<Arc<World>>,
    reloading: Arc<tokio::sync::Mutex<()>>,
    /// The host names the page answers to; `None`: any.
    hosts: Option<Vec<String>>,
    /// The game database's URL, when the page may change it.
    edit: Option<String>,
    /// smt's own configuration file, for the Settings tab ([`App::edit_settings`]).
    settings: OnceLock<Settings>,
}

type Shared = Arc<App>;

impl App {
    /// Reads the website database at `target` (as last built) and makes the app: the rooms
    /// from the MudPlay set `set`, the help from the assets folder `assets`. `hosts`: the host
    /// names to answer to (`None` for any). `edit`: the game database's URL, for a page that
    /// may change characters.
    pub async fn new(
        target: crate::webdb::Target,
        scripts: Option<PathBuf>,
        source: String,
        set: Option<PathBuf>,
        assets: Option<PathBuf>,
        hosts: Option<Vec<String>>,
        edit: Option<String>,
    ) -> Result<Shared> {
        let world = read(&target, &source, set.as_deref(), assets.as_deref()).await?;
        Ok(Arc::new(App {
            target,
            scripts,
            source,
            set,
            assets,
            world: RwLock::new(Arc::new(world)),
            reloading: Arc::new(tokio::sync::Mutex::new(())),
            hosts,
            edit,
            settings: OnceLock::new(),
        }))
    }

    /// Lets a page that may make changes change `settings` too, smt's own configuration file.
    pub fn edit_settings(&self, settings: Settings) {
        let _ = self.settings.set(settings);
    }

    /// The current snapshot.
    pub fn world(&self) -> Arc<World> {
        self.world.read().expect("not poisoned").clone()
    }

    /// `GET /api/meta`: the snapshot's, the scripts folder and how many packs are in it now,
    /// and whether the page may change characters and packs, and smt's settings.
    fn meta(&self) -> Value {
        let mut m = self.world().meta();
        m["edit"] = json!(self.edit.is_some());
        let scripts = self.scripts.as_deref();
        m["scripts"] = json!(scripts.map(|p| p.display().to_string()));
        m["counts"]["packs"] = json!(scripts.map_or(0, crate::pack_files::count));
        m["settings"] = json!(self.edit.is_some() && self.settings.get().is_some());
        m
    }

    /// Builds the website database again from scratch, reads it and swaps it in; what the
    /// build did. A build that fails leaves the page as it was.
    ///
    /// One is made at a time. Once started it runs to its end even when nobody waits for it any more: a request is dropped when its
    /// page is closed, and a build dropped halfway would still have its file open when the next
    /// one starts, which Windows refuses to remove.
    pub async fn reload(self: &Arc<Self>) -> Result<crate::webdb::Report> {
        let turn = self.reloading.clone().lock_owned().await;
        let app = self.clone();
        let build = tokio::spawn(async move {
            let done = app.rebuild().await;
            drop(turn);
            done
        });
        match build.await {
            Ok(done) => done,
            Err(e) => Err(Error::Invalid(format!(
                "building the website database: {e}"
            ))),
        }
    }

    async fn rebuild(&self) -> Result<crate::webdb::Report> {
        let report = build(&self.target, &self.source, self.scripts.as_deref()).await?;
        let w = read(
            &self.target,
            &self.source,
            self.set.as_deref(),
            self.assets.as_deref(),
        )
        .await?;
        *self.world.write().expect("not poisoned") = Arc::new(w);
        Ok(report)
    }
}

/// Builds the website database.
async fn build(
    target: &crate::webdb::Target,
    source: &str,
    scripts: Option<&std::path::Path>,
) -> Result<crate::webdb::Report> {
    crate::webdb::build(source, target, scripts).await
}

/// Reads the world from the website database at `target`; the database is closed after.
async fn read(
    target: &crate::webdb::Target,
    source: &str,
    set: Option<&std::path::Path>,
    assets: Option<&std::path::Path>,
) -> Result<World> {
    let db = Db::open(&target.url()).await?;
    let w = World::load(&db, source.to_string(), set, assets).await;
    db.close().await;
    w
}

/// The host names a listener on `addr` answers to: on a loopback address only the names of
/// this machine, so a web page elsewhere can't reach it through a name it controls (DNS
/// rebinding), and the same in a container whose port only this machine has; on any other
/// address, any name.
pub fn hosts_for(addr: &SocketAddr, in_container: bool) -> Option<Vec<String>> {
    (in_container || addr.ip().is_loopback()).then(|| {
        ["localhost", "127.0.0.1", "::1"]
            .iter()
            .map(|s| (*s).to_string())
            .collect()
    })
}

/// `smt serve`: builds the website database, then serves until stopped.
pub async fn serve(source: String, o: &Options) -> Result<String> {
    let others = !o.listen.ip().is_loopback();
    if o.edit.is_some() && others && !o.in_container {
        return Err(Error::Invalid(format!(
            "--edit is for a page only this machine can reach, and {} can be reached from others \
             (in a container, give --in-container)",
            o.listen
        )));
    }
    if others && o.in_container {
        eprintln!(
            "smt: listening on {} in a container, for this machine's names only. Publish the port \
             to this machine alone (-p 127.0.0.1:{port}:{port}): the page has no sign-in.",
            o.listen,
            port = o.listen.port()
        );
    } else if others {
        eprintln!(
            "smt: listening on {}, which other machines can reach. The page has no sign-in: \
             anyone who can reach it can read the whole world, characters included.",
            o.listen
        );
    }
    eprintln!(
        "smt: building the website database ({})",
        o.target.describe()
    );
    match build(&o.target, &source, o.scripts.as_deref()).await {
        Ok(r) => r.lines().iter().for_each(|l| eprintln!("smt: {l}")),
        // an earlier build is better than none
        Err(e) if o.target.exists().await.unwrap_or(false) => {
            eprintln!("smt: the build failed: {e}; serving the last one");
        }
        Err(e) => return Err(e),
    }
    let app = App::new(
        o.target.clone(),
        o.scripts.clone(),
        source,
        o.set.clone(),
        o.assets.clone(),
        hosts_for(&o.listen, o.in_container),
        o.edit.clone(),
    )
    .await?;
    if let Some(s) = &o.settings {
        app.edit_settings(s.clone());
    }
    report(&app.world());
    if o.edit.is_some() {
        eprintln!("smt: editing is on. Stop the silvermere server before changing anything");
    }
    if let Some(secs) = o.reload.filter(|&s| s > 0) {
        let app = app.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(std::time::Duration::from_secs(secs));
            tick.tick().await;
            loop {
                tick.tick().await;
                match app.reload().await {
                    Ok(r) => r.lines().iter().for_each(|l| eprintln!("smt: {l}")),
                    Err(e) => eprintln!("smt: rebuild: {e}"),
                }
            }
        });
    }
    let listener = tokio::net::TcpListener::bind(o.listen)
        .await
        .map_err(|e| Error::Invalid(format!("can't listen on {}: {e}", o.listen)))?;
    // a container's own address isn't one to open
    let at = if o.in_container && o.listen.ip().is_unspecified() {
        format!("127.0.0.1:{}", o.listen.port())
    } else {
        o.listen.to_string()
    };
    println!("smt: serving the world at http://{at}/ (Ctrl+C to stop)");
    axum::serve(listener, router(app.clone()))
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await
        .map_err(|e| Error::Invalid(format!("serving: {e}")))?;
    Ok(String::new())
}

fn report(w: &World) {
    match (&w.set, &w.set_error) {
        (Some((path, _)), _) => eprintln!("smt: rooms from the MudPlay set at {path}"),
        (None, Some(e)) => eprintln!("smt: {e}; rooms from the database instead"),
        (None, None) => eprintln!("smt: rooms from the database (no MudPlay set given)"),
    }
    match (&w.help_error, w.help.len()) {
        (Some(e), _) => eprintln!("smt: no help: {e}"),
        (None, 0) => eprintln!("smt: no help (no assets folder given)"),
        (None, n) => eprintln!("smt: {n} help topics"),
    }
    eprintln!(
        "smt: {} items, {} monsters, {} rooms on {} maps",
        w.items.len(),
        w.monsters.len(),
        w.rooms.len(),
        w.maps.len()
    );
}

/// The routes.
pub fn router(app: Shared) -> Router {
    Router::new()
        .route("/", get(|| async { asset("text/html", INDEX) }))
        .route(
            "/app.js",
            get(|| async { asset("text/javascript", APP_JS) }),
        )
        .route("/style.css", get(|| async { asset("text/css", STYLE) }))
        .route("/d3.min.js", get(|| async { asset("text/javascript", D3) }))
        .route(
            "/favicon.svg",
            get(|| async { asset("image/svg+xml", FAVICON) }),
        )
        .route("/api/meta", get(meta))
        .route("/api/search", get(search))
        .route("/api/items", get(items))
        .route("/api/items/{n}", get(item))
        .route("/api/monsters", get(monsters))
        .route("/api/monsters/{n}", get(monster))
        .route("/api/classes", get(classes))
        .route("/api/classes/{n}", get(class))
        .route("/api/classes/{n}/exp", get(class_exp))
        .route("/api/races", get(races))
        .route("/api/races/{n}", get(race))
        .route("/api/spells", get(spells))
        .route("/api/spells/{n}", get(spell))
        .route("/api/shops", get(shops))
        .route("/api/shops/{n}", get(shop))
        .route("/api/characters", get(characters))
        .route("/api/characters/{n}", get(character))
        .route("/api/gangs", get(gangs))
        .route("/api/gangs/{id}", get(gang))
        .route("/api/help", get(help_list))
        .route("/api/help/{id}", get(help_topic))
        .route("/api/maps", get(maps))
        .route("/api/maps/{map}/rooms", get(map_rooms))
        .route("/api/rooms/{map}/{room}", get(room))
        .route("/api/map/{map}", get(map_of))
        .route("/api/map/{map}/{room}", get(map_at))
        .route("/api/packs", get(packs::list))
        .route("/api/packs/{name}", get(packs::pack))
        .route("/api/reload", post(reload))
        .route(
            "/api/edit/settings",
            get(settings::form).post(settings::save),
        )
        .route("/api/edit/packs/{name}", post(packs::save))
        .route("/api/edit/characters/{n}", get(edit::form))
        .route("/api/edit/characters/{n}/money", post(edit::money))
        .route("/api/edit/characters/{n}/level", post(edit::level))
        .route("/api/edit/characters/{n}/give", post(edit::give))
        .fallback(|| async { not_found("no such page") })
        .layer(axum::middleware::from_fn_with_state(app.clone(), guard))
        .with_state(app)
}

const INDEX: &str = include_str!("assets/index.html");
const APP_JS: &str = include_str!("assets/app.js");
const STYLE: &str = include_str!("assets/style.css");
/// d3 7.9.0 (ISC licence, https://d3js.org), for the map's pan and zoom.
const D3: &str = include_str!("assets/d3.min.js");
const FAVICON: &str = include_str!("assets/favicon.svg");

fn asset(ty: &'static str, body: &'static str) -> Response {
    (
        [
            (header::CONTENT_TYPE, format!("{ty}; charset=utf-8")),
            (header::CACHE_CONTROL, "no-cache".to_string()),
        ],
        body,
    )
        .into_response()
}

fn ok(v: Value) -> Response {
    ([(header::CACHE_CONTROL, "no-store")], axum::Json(v)).into_response()
}

fn not_found(what: impl Into<String>) -> Response {
    (
        StatusCode::NOT_FOUND,
        axum::Json(json!({"error": what.into()})),
    )
        .into_response()
}

fn found(v: Option<Value>, what: impl FnOnce() -> String) -> Response {
    match v {
        Some(v) => ok(v),
        None => not_found(what()),
    }
}

type Q = Query<HashMap<String, String>>;

async fn meta(State(a): State<Shared>) -> Response {
    ok(a.meta())
}

async fn search(State(a): State<Shared>, Query(q): Q) -> Response {
    ok(a.world().search(q.get("q").map_or("", String::as_str)))
}

async fn items(State(a): State<Shared>, Query(q): Q) -> Response {
    ok(a.world().item_list(&q))
}

async fn item(State(a): State<Shared>, Path(n): Path<i64>) -> Response {
    found(a.world().item(n), || format!("no item {n}"))
}

async fn monsters(State(a): State<Shared>, Query(q): Q) -> Response {
    ok(a.world().monster_list(&q))
}

async fn monster(State(a): State<Shared>, Path(n): Path<i64>) -> Response {
    found(a.world().monster(n), || format!("no monster {n}"))
}

async fn classes(State(a): State<Shared>, Query(q): Q) -> Response {
    ok(a.world().class_list(&q))
}

async fn class(State(a): State<Shared>, Path(n): Path<i64>) -> Response {
    found(a.world().class(n), || format!("no class {n}"))
}

async fn class_exp(State(a): State<Shared>, Path(n): Path<i64>, Query(q): Q) -> Response {
    let race = q.get("race").map_or("", String::as_str);
    found(
        race.parse().ok().and_then(|r| a.world().class_exp(n, r)),
        || format!("no class {n} or no race {race:?}"),
    )
}

async fn races(State(a): State<Shared>, Query(q): Q) -> Response {
    ok(a.world().race_list(&q))
}

async fn race(State(a): State<Shared>, Path(n): Path<i64>) -> Response {
    found(a.world().race(n), || format!("no race {n}"))
}

async fn spells(State(a): State<Shared>, Query(q): Q) -> Response {
    ok(a.world().spell_list(&q))
}

async fn spell(State(a): State<Shared>, Path(n): Path<i64>) -> Response {
    found(a.world().spell(n), || format!("no spell {n}"))
}

async fn shops(State(a): State<Shared>, Query(q): Q) -> Response {
    ok(a.world().shop_list(&q))
}

async fn shop(State(a): State<Shared>, Path(n): Path<i64>) -> Response {
    found(a.world().shop(n), || format!("no shop {n}"))
}

async fn characters(State(a): State<Shared>, Query(q): Q) -> Response {
    ok(a.world().character_list(&q))
}

async fn character(State(a): State<Shared>, Path(n): Path<i64>) -> Response {
    found(a.world().character(n), || format!("no character {n}"))
}

async fn gangs(State(a): State<Shared>, Query(q): Q) -> Response {
    ok(a.world().gang_list(&q))
}

async fn gang(State(a): State<Shared>, Path(id): Path<i64>) -> Response {
    found(a.world().gang(id), || format!("no gang {id}"))
}

async fn help_list(State(a): State<Shared>, Query(q): Q) -> Response {
    ok(a.world().help_list(&q))
}

async fn help_topic(State(a): State<Shared>, Path(id): Path<String>) -> Response {
    found(a.world().help(&id), || format!("no help entry {id}"))
}

async fn maps(State(a): State<Shared>) -> Response {
    ok(a.world().map_list())
}

async fn map_rooms(State(a): State<Shared>, Path(map): Path<i64>, Query(q): Q) -> Response {
    found(a.world().map_rooms(map, &q), || format!("no map {map}"))
}

async fn room(State(a): State<Shared>, Path((map, room)): Path<(i64, i64)>) -> Response {
    found(a.world().room((map, room)), || {
        format!("no room {map}/{room}")
    })
}

async fn map_of(State(a): State<Shared>, Path(map): Path<i64>) -> Response {
    found(a.world().map_of(map), || format!("no map {map}"))
}

async fn map_at(State(a): State<Shared>, Path((map, room)): Path<(i64, i64)>) -> Response {
    found(a.world().map_at((map, room)), || {
        format!("no room {map}/{room}")
    })
}

async fn reload(State(a): State<Shared>) -> Response {
    match a.reload().await {
        Ok(_) => ok(a.meta()),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            axum::Json(json!({"error": e.to_string()})),
        )
            .into_response(),
    }
}

/// The host part of a `Host` header, lower case: `[::1]:8470` is `::1`.
fn host_name(host: &str) -> String {
    let host = host.trim();
    let name = if let Some(rest) = host.strip_prefix('[') {
        rest.split(']').next().unwrap_or("")
    } else {
        host.rsplit_once(':')
            .filter(|(_, port)| port.chars().all(|c| c.is_ascii_digit()))
            .map_or(host, |(h, _)| h)
    };
    name.to_ascii_lowercase()
}

/// Every request: the `Host` must be one the page answers to, and a POST must come from
/// the page itself (its `Origin`, when the browser sends one, is this host).
async fn guard(
    State(app): State<Shared>,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let headers = req.headers();
    let host = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if let Some(allowed) = &app.hosts
        && !allowed.contains(&host_name(host))
    {
        return (
            StatusCode::MISDIRECTED_REQUEST,
            format!(
                "smt serve doesn't answer to the name {:?}\n",
                host_name(host)
            ),
        )
            .into_response();
    }
    if req.method() == axum::http::Method::POST {
        let origin_ok = headers
            .get(header::ORIGIN)
            .and_then(|v| v.to_str().ok())
            .is_none_or(|o| {
                o.split_once("://")
                    .is_some_and(|(_, rest)| rest.eq_ignore_ascii_case(host))
            });
        if !origin_ok {
            return (StatusCode::FORBIDDEN, "cross-site request refused\n").into_response();
        }
    }
    next.run(req).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_names_without_ports() {
        assert_eq!(host_name("LocalHost:8470"), "localhost");
        assert_eq!(host_name("[::1]:8470"), "::1");
        assert_eq!(host_name("127.0.0.1"), "127.0.0.1");
    }

    #[test]
    fn loopback_answers_to_this_machine_only() {
        let lo: SocketAddr = "127.0.0.1:8470".parse().unwrap();
        assert!(
            hosts_for(&lo, false)
                .unwrap()
                .contains(&"localhost".to_string())
        );
        let any: SocketAddr = "0.0.0.0:8470".parse().unwrap();
        assert!(hosts_for(&any, false).is_none());
        // a container's port, which only this machine has
        assert_eq!(hosts_for(&any, true), hosts_for(&lo, false));
    }
}
