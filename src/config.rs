//! The configuration file: which database, and how to reach it.
//!
//! ```toml
//! database = "sqlite"            # or "postgres"; --sl and --pg override it
//!
//! [sqlite]
//! path = "/srv/silvermere/data/silvermere.db"
//!
//! [postgres]
//! host = "localhost"             # the default
//! port = 5432                    # the default
//! database = "silvermere"        # the default
//! user = "silvermere"            # -u/--user overrides it
//! password = "secret"            # -p/--password overrides it
//! ```
//!
//! `--db` gives the whole address in place of the file's.

use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::cli::Cli;
use crate::{Error, Result};

/// Which database.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Backend {
    /// The `[sqlite]` file.
    Sqlite,
    /// The `[postgres]` server.
    Postgres,
}

/// The `[sqlite]` table.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sqlite {
    /// The database file.
    pub path: PathBuf,
}

/// The `[postgres]` table.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Postgres {
    #[serde(default = "localhost")]
    pub host: String,
    #[serde(default = "pg_port")]
    pub port: u16,
    #[serde(default = "silvermere")]
    pub database: String,
    pub user: Option<String>,
    pub password: Option<String>,
    /// What `--db` had after a `?`, such as `sslmode=require`.
    #[serde(skip)]
    pub options: Option<String>,
}

fn localhost() -> String {
    "localhost".into()
}
fn pg_port() -> u16 {
    5432
}
fn silvermere() -> String {
    "silvermere".into()
}

/// The `[web]` table: `smt serve`'s settings.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Web {
    /// The address and port to listen on, `127.0.0.1:8470` by default (this machine only).
    pub listen: Option<String>,
    /// The MudPlay set folder the Rooms tab reads.
    pub mudplay_set: Option<PathBuf>,
    /// Read the world again this often, in seconds.
    pub reload: Option<u64>,
    /// The server's assets folder (with `WCCMMHLP.MSG`, the help), for the classes' help.
    pub assets: Option<PathBuf>,
    /// The server's scripts folder (with `packs` and `ids.lock`): its packs are run into the
    /// website database. Without one the site shows the world without them.
    pub scripts: Option<PathBuf>,
    /// The website database's file, on SQLite: `<name>.web.db` beside the live one unless set.
    pub database: Option<PathBuf>,
    /// The website database's schema in the live database, on PostgreSQL: `web` unless set.
    pub schema: Option<String>,
}

/// The file as written.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct File {
    pub database: Option<Backend>,
    pub sqlite: Option<Sqlite>,
    pub postgres: Option<Postgres>,
    #[serde(default)]
    pub web: Web,
}

/// The file with the command line's overrides applied.
#[derive(Debug, Clone)]
pub struct Config {
    pub backend: Backend,
    pub sqlite: Option<Sqlite>,
    pub postgres: Option<Postgres>,
    pub web: Web,
}

/// The configuration file to read: `--config`, then `$SMT_CONFIG`, then `./smt.toml`,
/// then `smt/smt.toml` in the user's configuration directory.
pub fn find(cli: &Cli) -> Result<PathBuf> {
    if let Some(p) = &cli.config {
        return Ok(p.clone());
    }
    if let Some(p) = std::env::var_os("SMT_CONFIG") {
        return Ok(PathBuf::from(p));
    }
    let mut tried = vec![PathBuf::from("smt.toml")];
    if let Some(dir) = dirs::config_dir() {
        tried.push(dir.join("smt").join("smt.toml"));
    }
    if let Some(p) = tried.iter().find(|p| p.is_file()) {
        return Ok(p.clone());
    }
    let tried: Vec<String> = tried.iter().map(|p| p.display().to_string()).collect();
    Err(Error::Config(format!(
        "no configuration file: give --config or set SMT_CONFIG (looked for {})",
        tried.join(" and ")
    )))
}

/// Reads the configuration and applies `--db`, `--pg`/`--sl`, `-u` and `-p`. With `--db` it
/// can do without a file, unless `--config` or `$SMT_CONFIG` names one.
pub fn load(cli: &Cli) -> Result<Config> {
    let path = match find(cli) {
        Err(_) if cli.db.is_some() => return apply(File::default(), cli),
        path => path?,
    };
    let text = std::fs::read_to_string(&path)
        .map_err(|e| Error::Config(format!("{}: {e}", path.display())))?;
    let file = parse(&text).map_err(|e| Error::Config(format!("{}: {e}", path.display())))?;
    apply(file, cli)
}

/// Parses the text of a configuration file.
pub fn parse(text: &str) -> std::result::Result<File, toml::de::Error> {
    toml::from_str(text)
}

/// Puts the `--db` address in the file's place: the database it names, on the server it
/// names. A PostgreSQL address with no user takes the file's user and password. An error
/// never repeats the address, which may hold a password.
fn at(file: &mut File, address: &str) -> Result<()> {
    let lower = address.to_ascii_lowercase();
    if !lower.starts_with("postgres:") && !lower.starts_with("postgresql:") {
        let path = match lower.strip_prefix("sqlite:") {
            Some(p) => {
                let p = &address[address.len() - p.len()..];
                p.strip_prefix("//").unwrap_or(p)
            }
            None if address.contains("://") => {
                return Err(Error::Config(
                    "--db: the address starts with postgres:// or sqlite:".into(),
                ));
            }
            None => address,
        };
        let path = path.split_once('?').map_or(path, |(p, _)| p);
        if path.is_empty() {
            return Err(Error::Config("--db: sqlite: needs the file".into()));
        }
        file.database = Some(Backend::Sqlite);
        file.sqlite = Some(Sqlite { path: path.into() });
        return Ok(());
    }
    let bad = |why: &str| {
        Error::Config(format!(
            "--db: {why} (like postgres://user:password@localhost:5432/silvermere)"
        ))
    };
    let url = url::Url::parse(address).map_err(|e| bad(&e.to_string()))?;
    let host = url
        .host_str()
        .filter(|h| !h.is_empty())
        .ok_or_else(|| bad("the address names no host"))?;
    let text = |s: &str| decode(s).ok_or_else(|| bad("a % code that isn't text"));
    let old = file.postgres.take();
    let (user, password) = if url.username().is_empty() && url.password().is_none() {
        old.map_or((None, None), |p| (p.user, p.password))
    } else {
        let user = Some(text(url.username())?).filter(|u| !u.is_empty());
        (user, url.password().map(text).transpose()?)
    };
    let database = text(url.path().trim_start_matches('/'))?;
    file.database = Some(Backend::Postgres);
    file.postgres = Some(Postgres {
        host: host.into(),
        port: url.port().unwrap_or_else(pg_port),
        database: if database.is_empty() {
            silvermere()
        } else {
            database
        },
        user,
        password,
        options: url.query().map(Into::into),
    });
    Ok(())
}

/// An address like the `--db` one, without its secrets: the same kind of database, and a
/// user only if it had one. A SQLite address is as it was.
pub fn stand_in(address: &str) -> String {
    let lower = address.to_ascii_lowercase();
    if !lower.starts_with("postgres:") && !lower.starts_with("postgresql:") {
        return address.into();
    }
    let user =
        url::Url::parse(address).is_ok_and(|u| !u.username().is_empty() || u.password().is_some());
    if user {
        "postgres://given@localhost".into()
    } else {
        "postgres://localhost".into()
    }
}

/// The text a URL's part stands for: `encode` undone.
fn decode(s: &str) -> Option<String> {
    let mut out = Vec::new();
    let mut rest = s.as_bytes();
    while let Some((&b, after)) = rest.split_first() {
        rest = after;
        if b == b'%' {
            let code = std::str::from_utf8(after.get(..2)?).ok()?;
            out.push(u8::from_str_radix(code, 16).ok()?);
            rest = &after[2..];
        } else {
            out.push(b);
        }
    }
    String::from_utf8(out).ok()
}

/// The file with the command line's overrides.
pub fn apply(mut file: File, cli: &Cli) -> Result<Config> {
    if let Some(address) = &cli.db {
        at(&mut file, address)?;
    }
    let backend = if cli.pg {
        Backend::Postgres
    } else if cli.sl {
        Backend::Sqlite
    } else {
        match (file.database, &file.sqlite, &file.postgres) {
            (Some(b), _, _) => b,
            (None, Some(_), None) => Backend::Sqlite,
            (None, None, Some(_)) => Backend::Postgres,
            _ => {
                return Err(Error::Config(
                    "the configuration needs `database = \"sqlite\"` or `\"postgres\"` \
                     (or give --sl or --pg)"
                        .into(),
                ));
            }
        }
    };
    let mut postgres = file.postgres;
    if cli.user.is_some() || cli.password.is_some() {
        if backend != Backend::Postgres {
            return Err(Error::Config(
                "-u/--user and -p/--password are for PostgreSQL".into(),
            ));
        }
        let pg = postgres.get_or_insert_with(|| Postgres {
            host: localhost(),
            port: pg_port(),
            database: silvermere(),
            user: None,
            password: None,
            options: None,
        });
        if let Some(u) = &cli.user {
            pg.user = Some(u.clone());
        }
        if let Some(p) = &cli.password {
            pg.password = Some(p.clone());
        }
    }
    Ok(Config {
        backend,
        sqlite: file.sqlite,
        postgres,
        web: file.web,
    })
}

impl Config {
    /// The connection URL of the chosen database.
    pub fn url(&self) -> Result<String> {
        match self.backend {
            Backend::Sqlite => {
                let s = self.sqlite.as_ref().ok_or_else(|| {
                    Error::Config("the configuration has no [sqlite] table".into())
                })?;
                sqlite_url(&s.path)
            }
            Backend::Postgres => {
                let p = self.postgres.as_ref().ok_or_else(|| {
                    Error::Config("the configuration has no [postgres] table".into())
                })?;
                Ok(postgres_url(p))
            }
        }
    }
}

impl Config {
    /// Where `smt serve` builds the website database (`crate::webdb`).
    pub fn web_target(&self) -> Result<crate::webdb::Target> {
        use crate::webdb::Target;
        match self.backend {
            Backend::Sqlite => {
                let live = self
                    .sqlite
                    .as_ref()
                    .ok_or_else(|| Error::Config("the configuration has no [sqlite] table".into()))?
                    .path
                    .clone();
                let path = self
                    .web
                    .database
                    .clone()
                    .unwrap_or_else(|| Target::beside(&live));
                if path == live {
                    return Err(Error::Config(
                        "[web] database is the live database: name another file".into(),
                    ));
                }
                Ok(Target::Sqlite { path, live })
            }
            Backend::Postgres => Ok(Target::Postgres {
                url: self.url()?,
                schema: self.web.schema.clone().unwrap_or_else(|| "web".into()),
            }),
        }
    }

    /// Which database, for showing: the SQLite file, or the PostgreSQL server and database
    /// (never the user or password).
    pub fn describe(&self) -> String {
        match self.backend {
            Backend::Sqlite => self.sqlite.as_ref().map_or_else(
                || "sqlite".into(),
                |s| format!("sqlite {}", s.path.display()),
            ),
            Backend::Postgres => self.postgres.as_ref().map_or_else(
                || "postgres".into(),
                |p| format!("postgres {}:{}/{}", p.host, p.port, p.database),
            ),
        }
    }
}

/// An existing SQLite file opened for reading and writing (never created: a wrong path is
/// an error, not a new empty world).
fn sqlite_url(path: &Path) -> Result<String> {
    if !path.is_file() {
        return Err(Error::Config(format!(
            "no SQLite database at {}",
            path.display()
        )));
    }
    let p = path.display().to_string().replace('\\', "/");
    Ok(format!("sqlite:{p}?mode=rw"))
}

fn postgres_url(p: &Postgres) -> String {
    let auth = match (&p.user, &p.password) {
        (Some(u), Some(pw)) => format!("{}:{}@", encode(u), encode(pw)),
        (Some(u), None) => format!("{}@", encode(u)),
        (None, Some(pw)) => format!(":{}@", encode(pw)),
        (None, None) => String::new(),
    };
    let options = p.options.as_ref().map(|o| format!("?{o}"));
    format!(
        "postgres://{auth}{}:{}/{}{}",
        p.host,
        p.port,
        encode(&p.database),
        options.unwrap_or_default()
    )
}

/// Percent-encodes everything but the URL's unreserved characters.
fn encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    fn cli(args: &[&str]) -> Cli {
        let mut v = vec!["smt"];
        v.extend_from_slice(args);
        v.push("characters");
        Cli::parse_from(v)
    }

    const BOTH: &str = r#"
database = "sqlite"
[sqlite]
path = "w.db"
[postgres]
user = "sm"
password = "p@ss word"
"#;

    #[test]
    fn the_file_picks_the_database_and_the_flags_override_it() {
        let f = || parse(BOTH).unwrap();
        assert_eq!(apply(f(), &cli(&[])).unwrap().backend, Backend::Sqlite);
        let pg = apply(f(), &cli(&["--pg"])).unwrap();
        assert_eq!(pg.backend, Backend::Postgres);
        assert_eq!(
            pg.url().unwrap(),
            "postgres://sm:p%40ss%20word@localhost:5432/silvermere"
        );
        let file = parse("database = \"postgres\"\n[sqlite]\npath = \"w.db\"").unwrap();
        assert_eq!(
            apply(file, &cli(&["--sl"])).unwrap().backend,
            Backend::Sqlite
        );
    }

    #[test]
    fn pg_and_sl_cant_both_be_given() {
        let mut v = vec!["smt", "--pg", "--sl", "characters"];
        assert!(Cli::try_parse_from(&v).is_err());
        v.retain(|a| *a != "--sl");
        assert!(Cli::try_parse_from(&v).is_ok());
    }

    #[test]
    fn user_and_password_override_the_file() {
        let c = apply(
            parse(BOTH).unwrap(),
            &cli(&["--pg", "-u", "root", "-p", "x"]),
        )
        .unwrap();
        assert_eq!(
            c.url().unwrap(),
            "postgres://root:x@localhost:5432/silvermere"
        );
        let c = apply(
            parse("[postgres]\nhost = \"db\"\nport = 6000\ndatabase = \"w\"").unwrap(),
            &cli(&["--user", "me"]),
        )
        .unwrap();
        assert_eq!(c.url().unwrap(), "postgres://me@db:6000/w");
    }

    #[test]
    fn user_and_password_are_for_postgres() {
        let e = apply(parse(BOTH).unwrap(), &cli(&["-u", "root"])).unwrap_err();
        assert!(e.to_string().contains("for PostgreSQL"), "{e}");
    }

    #[test]
    fn one_table_is_enough_and_two_need_a_choice() {
        let c = apply(parse("[sqlite]\npath = \"w.db\"").unwrap(), &cli(&[])).unwrap();
        assert_eq!(c.backend, Backend::Sqlite);
        let f = parse("[sqlite]\npath = \"w.db\"\n[postgres]\n").unwrap();
        assert!(apply(f, &cli(&[])).is_err());
    }

    #[test]
    fn a_missing_sqlite_file_is_an_error_not_a_new_world() {
        let c = apply(parse("[sqlite]\npath = \"no/such.db\"").unwrap(), &cli(&[])).unwrap();
        assert!(
            c.url()
                .unwrap_err()
                .to_string()
                .contains("no SQLite database")
        );
    }

    #[test]
    fn the_web_table_and_the_description() {
        let f = parse("[sqlite]\npath = \"w.db\"\n[web]\nlisten = \"0.0.0.0:9000\"\nreload = 60")
            .unwrap();
        assert_eq!(f.web.listen.as_deref(), Some("0.0.0.0:9000"));
        assert_eq!(f.web.reload, Some(60));
        assert!(parse("[sqlite]\npath = \"w.db\"\n[web]\nport = 1").is_err());
        let c = apply(parse(BOTH).unwrap(), &cli(&["--pg"])).unwrap();
        assert_eq!(c.describe(), "postgres localhost:5432/silvermere");
        assert!(!c.describe().contains("p@ss"));
    }

    #[test]
    fn the_website_database_is_beside_the_live_one_or_where_set() {
        use crate::webdb::Target;
        let live = std::env::temp_dir().join("smt-config-test.db");
        std::fs::write(&live, b"").unwrap();
        let text = format!("[sqlite]\npath = {:?}\n", live.display().to_string());
        let c = apply(parse(&text).unwrap(), &cli(&[])).unwrap();
        assert_eq!(
            c.web_target().unwrap(),
            Target::Sqlite {
                path: live.with_file_name("smt-config-test.web.db"),
                live: live.clone()
            }
        );
        let same = format!("{text}[web]\ndatabase = {:?}\n", live.display().to_string());
        let c = apply(parse(&same).unwrap(), &cli(&[])).unwrap();
        assert!(c.web_target().is_err());
        let pg = apply(
            parse("[postgres]\nuser = \"u\"\n[web]\nschema = \"site\"").unwrap(),
            &cli(&[]),
        )
        .unwrap();
        assert!(matches!(
            pg.web_target().unwrap(),
            Target::Postgres { schema, .. } if schema == "site"
        ));
        let _ = std::fs::remove_file(live);
    }

    #[test]
    fn the_files_port_is_the_one_every_command_and_the_web_page_use() {
        let c = apply(
            parse("[postgres]\nport = 5433\nuser = \"u\"").unwrap(),
            &cli(&[]),
        )
        .unwrap();
        assert_eq!(c.url().unwrap(), "postgres://u@localhost:5433/silvermere");
        assert_eq!(c.describe(), "postgres localhost:5433/silvermere");
        assert!(c.web_target().unwrap().url().contains("@localhost:5433/"));
    }

    #[test]
    fn db_gives_the_whole_address_over_the_file() {
        let at = |args: &[&str]| apply(parse(BOTH).unwrap(), &cli(args));
        let c = at(&["--db", "postgres://me:p%40w@db:6000/w?sslmode=require"]).unwrap();
        assert_eq!(c.backend, Backend::Postgres);
        assert_eq!(
            c.url().unwrap(),
            "postgres://me:p%40w@db:6000/w?sslmode=require"
        );
        assert_eq!(c.describe(), "postgres db:6000/w");
        // with nobody in it, the file's user and password; -u and -p over either
        let c = at(&["--db", "postgresql://localhost:5433"]).unwrap();
        assert_eq!(
            c.url().unwrap(),
            "postgres://sm:p%40ss%20word@localhost:5433/silvermere"
        );
        let c = at(&["--db", "postgres://me@db/w", "-p", "x"]).unwrap();
        assert_eq!(c.url().unwrap(), "postgres://me:x@db:5432/w");
        // SQLite, by address or by file
        for a in ["sqlite:C:/x/w.db", "sqlite://C:/x/w.db", "C:/x/w.db"] {
            let c = at(&["--db", a]).unwrap();
            assert_eq!(c.backend, Backend::Sqlite, "{a}");
            assert_eq!(c.sqlite.unwrap().path, PathBuf::from("C:/x/w.db"), "{a}");
        }
        // nothing in the file at all
        let c = apply(File::default(), &cli(&["--db", "postgres://u:p@h/w"])).unwrap();
        assert_eq!(c.url().unwrap(), "postgres://u:p@h:5432/w");
    }

    #[test]
    fn a_db_address_that_cant_be_read_is_an_error_without_its_password() {
        for a in [
            "mysql://u:hunter2@h/w",
            "postgres://u:hunter2@h:port/w",
            "postgres://u:hunter2@/w",
            "postgres://u:hunter2%zz@h/w",
            "sqlite:",
        ] {
            let e = apply(File::default(), &cli(&["--db", a])).unwrap_err();
            assert!(!e.to_string().contains("hunter2"), "{e}");
            assert!(e.to_string().contains("--db"), "{e}");
        }
        assert!(Cli::try_parse_from(["smt", "--db", "w.db", "--pg", "characters"]).is_err());
    }

    #[test]
    fn unknown_keys_are_refused() {
        assert!(parse("[sqlite]\npaht = \"w.db\"").is_err());
    }

    #[test]
    fn the_example_config_reads() {
        let file = parse(include_str!("../smt.example.toml")).unwrap();
        let c = apply(file.clone(), &cli(&[])).unwrap();
        assert_eq!(c.backend, Backend::Sqlite);
        assert_eq!(
            c.sqlite.unwrap().path,
            PathBuf::from("/srv/silvermere/data/silvermere.db")
        );
        let pg = apply(file, &cli(&["--pg"])).unwrap();
        assert_eq!(
            pg.url().unwrap(),
            "postgres://silvermere:change-me@localhost:5432/silvermere"
        );
    }
}
