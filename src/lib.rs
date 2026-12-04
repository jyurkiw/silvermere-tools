//! smt (silvermere manipulation tools): one command line for looking at and changing a
//! silvermere world's database.
//!
//! [`run`] takes the parsed command line and returns the text to print, so the tests drive
//! the same code the binary does.

pub mod characters;
pub mod cli;
pub mod config;
pub mod db;
pub mod table;

use cli::{Cli, Command};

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
}

/// Our results.
pub type Result<T> = std::result::Result<T, Error>;

/// Runs the command on the configured database; the text to print.
pub async fn run(cli: Cli) -> Result<String> {
    let cfg = config::load(&cli)?;
    let db = db::Db::open(&cfg.url()?).await?;
    let out = match &cli.command {
        Command::Characters(c) => characters::list(&db, c).await,
    };
    db.close().await;
    out
}
