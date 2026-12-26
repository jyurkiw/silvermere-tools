#![recursion_limit = "256"]
//! smt (silvermere manipulation tools): one command line for looking at and changing a
//! silvermere world's database.
//!
//! [`run`] takes the parsed command line and returns the text to print, so the tests drive
//! the same code the binary does.

pub mod change;
pub mod characters;
pub mod cli;
pub mod config;
pub mod db;
pub mod edit;
pub mod inventory;
pub mod items;
pub mod lookup;
pub mod maps;
pub mod monsters;
pub mod mudplay;
pub mod pack_files;
pub mod packs;
pub mod progression;
pub mod settings;
pub mod table;
pub mod wealth;
pub mod web;
pub mod webdb;

use cli::{CharacterAction, Cli, Command, ItemAction, MapAction, MonsterAction, SetWhat, View};

/// What can go wrong.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The configuration file or a connection argument.
    #[error("{0}")]
    Config(String),
    /// Opening the database.
    #[error("database: {0}")]
    Open(#[from] silvermere_db::DbError),
    /// A query.
    #[error("database: {0}")]
    Query(#[from] sqlx::Error),
    /// Nothing matched what was asked for.
    #[error("{0}")]
    NotFound(String),
    /// An argument that can't be used.
    #[error("{0}")]
    Invalid(String),
    /// A change asked for while a server holds the database's lock (who holds it).
    #[error("the server is running, and would write over the change: stop it first ({0})")]
    Running(String),
    /// What was to be changed has changed since it was read.
    #[error("{0}")]
    Changed(String),
}

/// Our results.
pub type Result<T> = std::result::Result<T, Error>;

/// Runs the command on the configured database; the text to print.
pub async fn run(cli: Cli) -> Result<String> {
    let cfg = config::load(&cli)?;
    let url = cfg.url()?;
    let db = db::Db::open(&url).await?;
    // held until the change is made
    let _guard = if cli.command.changes() {
        match edit::lock(&url).await {
            Ok(g) => Some(g),
            Err(e) => return finish(&db, Err(e)).await,
        }
    } else {
        None
    };
    let out = match &cli.command {
        Command::Characters(c) => characters::list(&db, c.view.as_ref()).await,
        Command::Character(c) => {
            let view = match &c.action {
                None => None,
                Some(CharacterAction::Full) => Some(View::Full),
                Some(CharacterAction::Locations) => Some(View::Locations),
                Some(CharacterAction::Add { what, amount }) => {
                    return finish(&db, change::add(&db, &c.who, *what, *amount).await).await;
                }
                Some(CharacterAction::Set {
                    what: SetWhat::Location { place },
                }) => {
                    return finish(&db, change::set_location(&db, &c.who, place).await).await;
                }
            };
            characters::one(&db, &c.who, view.as_ref()).await
        }
        Command::Item { action } => match action {
            ItemAction::Search { pattern } => items::search(&db, pattern).await,
            ItemAction::Categories => items::categories(&db).await,
            ItemAction::List { category, pattern } => {
                items::list(&db, category, pattern.as_deref()).await
            }
            ItemAction::Grant {
                item,
                character,
                count,
            } => inventory::grant(&db, item, character, *count).await,
            ItemAction::Remove {
                item,
                character,
                count,
            } => inventory::remove(&db, item, character, *count).await,
        },
        Command::Map { map, action } => match (map, action) {
            (None, MapAction::List) => maps::list(&db).await,
            (Some(m), MapAction::List) => maps::names(&db, m).await,
            (Some(m), MapAction::Search { pattern }) => maps::search(&db, m, pattern).await,
            (None, MapAction::Search { .. }) => Err(Error::Invalid(
                "which map? smt map <map> search <pattern>".into(),
            )),
        },
        Command::Monster { action } => match action {
            MonsterAction::Search { pattern } => monsters::search(&db, pattern).await,
            MonsterAction::Display { who } => monsters::display(&db, who).await,
            MonsterAction::Location { who } => monsters::location(&db, who).await,
        },
        Command::MudplaySet(a) => {
            let options = mudplay::Options {
                base: a.base.clone(),
                out: a.out.clone(),
                scripts: a.scripts.clone(),
                verify: a.verify,
            };
            mudplay::build(&db, &options).await
        }
        Command::Serve(a) => {
            let listen = match (a.listen, &cfg.web.listen) {
                (Some(l), _) => l,
                (None, Some(l)) => l.parse().map_err(|_| {
                    Error::Config(format!(
                        "[web] listen = {l:?} isn't an address and port, like \"127.0.0.1:8470\""
                    ))
                })?,
                (None, None) if a.in_container => {
                    web::CONTAINER_LISTEN.parse().expect("a valid address")
                }
                (None, None) => web::DEFAULT_LISTEN.parse().expect("a valid address"),
            };
            let options = web::Options {
                listen,
                in_container: a.in_container,
                set: a
                    .mudplay_set
                    .clone()
                    .or_else(|| cfg.web.mudplay_set.clone()),
                reload: a.reload.or(cfg.web.reload),
                assets: a.assets.clone().or_else(|| cfg.web.assets.clone()),
                scripts: a.scripts.clone().or_else(|| cfg.web.scripts.clone()),
                target: cfg.web_target()?,
                edit: a.edit.then_some(url),
                settings: match config::find(&cli) {
                    _ if !a.edit => None,
                    // with --db there may be no file to change
                    Err(_) if cli.db.is_some() => None,
                    path => Some(settings::Settings::new(&path?, &cli)?),
                },
            };
            // the page reads only the website database
            db.close().await;
            return web::serve(cfg.describe(), &options).await;
        }
    };
    finish(&db, out).await
}

async fn finish(db: &db::Db, out: Result<String>) -> Result<String> {
    db.close().await;
    out
}
