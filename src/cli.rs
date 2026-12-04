//! The command line.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand};

/// smt (silvermere manipulation tools): look at and change a silvermere world's database.
///
/// Changes are written straight to the database. Stop the silvermere server first: it keeps
/// the world in memory and writes it back, so anything changed while it runs is overwritten.
#[derive(Debug, Parser)]
#[command(name = "smt", version)]
pub struct Cli {
    /// The configuration file. Without it: $SMT_CONFIG, then smt.toml in the current
    /// directory, then smt/smt.toml in your configuration directory.
    #[arg(long, global = true, value_name = "FILE")]
    pub config: Option<PathBuf>,
    /// Use the PostgreSQL database of the configuration, whatever its `database` says.
    #[arg(long, global = true, conflicts_with = "sl")]
    pub pg: bool,
    /// Use the SQLite database of the configuration, whatever its `database` says.
    #[arg(long, global = true)]
    pub sl: bool,
    /// The PostgreSQL user, over the configuration's.
    #[arg(short = 'u', long, global = true)]
    pub user: Option<String>,
    /// The PostgreSQL password, over the configuration's.
    #[arg(short = 'p', long, global = true)]
    pub password: Option<String>,
    #[command(subcommand)]
    pub command: Command,
}

/// The commands.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// List the characters.
    Characters(CharactersArgs),
}

/// `smt characters`.
#[derive(Debug, Args)]
pub struct CharactersArgs {}
