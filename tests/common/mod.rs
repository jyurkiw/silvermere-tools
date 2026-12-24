//! The test world: a fresh, migrated silvermere database (SQLite, or PostgreSQL when
//! SILVERMERE_DATABASE_URL names a server), a configuration file pointing smt at it, and
//! helpers to seed rows and run commands.

#![allow(dead_code)]

use std::collections::HashMap;
use std::path::PathBuf;

use clap::Parser;
use silvermere_db::dialect::Dialect;
use silvermere_db::pool::TestDb;
use sqlx::{AssertSqlSafe, Row};

/// A value for a seeded column.
#[derive(Clone)]
pub enum V {
    I(i64),
    T(&'static str),
    S(String),
    /// A boolean column (TRUE or FALSE, which SQLite and Postgres both take).
    B(bool),
}

pub struct World {
    pub db: TestDb,
    _dir: tempfile::TempDir,
    pub config: PathBuf,
    /// A scripts folder whose packs a build runs.
    pub scripts: Option<PathBuf>,
    /// This world's own website schema, on PostgreSQL.
    web_schema: String,
}

static WEB_SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// A fresh world with no rows.
pub async fn world() -> World {
    let db = TestDb::from_env().await.expect("a test database");
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("smt.toml");
    std::fs::write(&config, config_for(db.url())).unwrap();
    let n = WEB_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    World {
        db,
        _dir: dir,
        config,
        scripts: None,
        web_schema: format!("web_{}_{n}", std::process::id()),
    }
}

impl World {
    /// Where this world's website database is built: a file in its folder, or a schema of
    /// its own.
    pub fn web_target(&self) -> silvermere_tools::webdb::Target {
        use silvermere_tools::webdb::Target;
        let url = self.db.url();
        match url.strip_prefix("sqlite:") {
            Some(rest) => {
                let live = rest.trim_start_matches("//").split('?').next().unwrap();
                Target::Sqlite {
                    path: self._dir.path().join("web.db"),
                    live: PathBuf::from(live),
                }
            }
            None => Target::Postgres {
                url: url.to_string(),
                schema: self.web_schema.clone(),
            },
        }
    }

    /// A scripts folder in this world's folder with `files` (paths under it, and their text).
    pub fn scripts_with(&mut self, files: &[(&str, &str)]) {
        let dir = self._dir.path().join("scripts");
        for (path, text) in files {
            let p = dir.join(path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        self.scripts = Some(dir);
    }
}

/// The configuration that reaches the database at `url`.
fn config_for(url: &str) -> String {
    if let Some(rest) = url.strip_prefix("sqlite:") {
        let path = rest.trim_start_matches("//");
        let path = path.split('?').next().unwrap();
        format!("database = \"sqlite\"\n[sqlite]\npath = '{path}'\n")
    } else {
        // postgres://user:password@host:port/database
        let rest = url.split("://").nth(1).unwrap();
        let (auth, place) = rest.rsplit_once('@').unwrap();
        let (user, password) = auth.split_once(':').unwrap_or((auth, ""));
        let (hostport, database) = place.split_once('/').unwrap();
        let database = database.split('?').next().unwrap();
        let (host, port) = hostport.split_once(':').unwrap_or((hostport, "5432"));
        format!(
            "database = \"postgres\"\n[postgres]\nhost = '{host}'\nport = {port}\n\
             database = '{database}'\nuser = '{user}'\npassword = '{password}'\n"
        )
    }
}

impl World {
    /// Runs `smt <args>` against the world.
    pub async fn smt(&self, args: &[&str]) -> Result<String, String> {
        let config = self.config.display().to_string();
        let mut v = vec!["smt", "--config", config.as_str()];
        v.extend_from_slice(args);
        let cli = silvermere_tools::cli::Cli::try_parse_from(v).map_err(|e| e.to_string())?;
        silvermere_tools::run(cli).await.map_err(|e| e.to_string())
    }

    /// `smt <args>`, which must succeed.
    pub async fn ok(&self, args: &[&str]) -> String {
        self.smt(args)
            .await
            .unwrap_or_else(|e| panic!("smt {args:?}: {e}"))
    }

    /// `smt <args>`, which must fail; the error.
    pub async fn err(&self, args: &[&str]) -> String {
        match self.smt(args).await {
            Ok(out) => panic!("smt {args:?} succeeded:\n{out}"),
            Err(e) => e,
        }
    }

    /// The NOT NULL columns of `table` with a filler value for their type.
    async fn fillers(&self, table: &str) -> Vec<(String, String)> {
        let pool = self.db.pool();
        let mut out = Vec::new();
        match self.db.dialect() {
            Dialect::Sqlite => {
                let rows = sqlx::query(AssertSqlSafe(format!(
                    "SELECT name, type, \"notnull\" AS nn, pk FROM pragma_table_info('{table}')"
                )))
                .fetch_all(&pool)
                .await
                .unwrap();
                for r in rows {
                    let (name, ty, nn, pk): (String, String, i64, i64) =
                        (r.get("name"), r.get("type"), r.get("nn"), r.get("pk"));
                    if nn == 1 && !(pk == 1 && ty == "INTEGER" && name == "id") {
                        let v = if ty.contains("TEXT") { "''" } else { "0" };
                        out.push((name, v.to_string()));
                    }
                }
            }
            Dialect::Postgres => {
                let rows = sqlx::query(AssertSqlSafe(format!(
                    "SELECT column_name::text AS name, data_type::text AS ty, \
                     (column_default IS NOT NULL)::int AS def FROM information_schema.columns \
                     WHERE table_name = '{table}' AND table_schema = current_schema() \
                     AND is_nullable = 'NO'"
                )))
                .fetch_all(&pool)
                .await
                .unwrap();
                for r in rows {
                    let (name, ty, def): (String, String, i32) =
                        (r.get("name"), r.get("ty"), r.get("def"));
                    if def == 1 {
                        continue;
                    }
                    let v = match ty.as_str() {
                        "text" | "character varying" => "''",
                        "boolean" => "false",
                        t if t.starts_with("timestamp") => "now()",
                        "bytea" => "''::bytea",
                        _ => "0",
                    };
                    out.push((name, v.to_string()));
                }
            }
        }
        out
    }

    /// Inserts a row of `table` with `cols` set and every other NOT NULL column zero or
    /// empty.
    pub async fn insert(&self, table: &str, cols: &[(&str, V)]) {
        let mut seen = std::collections::HashSet::new();
        assert!(
            cols.iter().all(|(c, _)| seen.insert(*c)),
            "a column given twice for {table}"
        );
        let given: HashMap<&str, &V> = cols.iter().map(|(c, v)| (*c, v)).collect();
        let mut names = Vec::new();
        let mut values = Vec::new();
        for (name, filler) in self.fillers(table).await {
            if !given.contains_key(name.as_str()) {
                names.push(format!("\"{name}\""));
                values.push(filler);
            }
        }
        for (c, v) in cols {
            names.push(format!("\"{c}\""));
            values.push(match v {
                V::I(i) => i.to_string(),
                V::T(s) => format!("'{}'", s.replace('\'', "''")),
                V::S(s) => format!("'{}'", s.replace('\'', "''")),
                V::B(b) => if *b { "TRUE" } else { "FALSE" }.to_string(),
            });
        }
        let sql = format!(
            "INSERT INTO {table} ({}) VALUES ({})",
            names.join(", "),
            values.join(", ")
        );
        sqlx::query(AssertSqlSafe(sql))
            .execute(&self.db.pool())
            .await
            .unwrap_or_else(|e| panic!("insert into {table}: {e}"));
    }

    /// Runs one statement.
    pub async fn exec(&self, sql: &str) {
        sqlx::query(AssertSqlSafe(sql.to_string()))
            .execute(&self.db.pool())
            .await
            .unwrap_or_else(|e| panic!("{sql}: {e}"));
    }

    /// One integer from a query.
    pub async fn int(&self, sql: &str) -> i64 {
        let r = sqlx::query(AssertSqlSafe(sql.to_string()))
            .fetch_one(&self.db.pool())
            .await
            .unwrap_or_else(|e| panic!("{sql}: {e}"));
        r.try_get::<i64, _>(0).unwrap()
    }

    /// An account and its character; the character's id.
    pub async fn character(&self, first: &str, last: &str, cols: &[(&str, V)]) -> i64 {
        let user = first.to_lowercase();
        self.insert("accounts", &[("username", V::S(user.clone()))])
            .await;
        let account = self
            .int(&format!(
                "SELECT id FROM accounts WHERE username = '{user}'"
            ))
            .await;
        let mut all = vec![
            ("account_id", V::I(account)),
            ("userid", V::S(user.clone())),
            ("firstname", V::S(first.to_string())),
            ("lastname", V::S(last.to_string())),
        ];
        for (c, v) in cols {
            all.push((c, v.clone()));
        }
        self.insert("characters", &all).await;
        self.int(&format!(
            "SELECT id FROM characters WHERE userid = '{user}'"
        ))
        .await
    }
}
