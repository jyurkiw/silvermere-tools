//! The website database: the world as `smt serve` shows it, built from the live database
//! and the server's script packs, and rebuilt from scratch on each reload.
//!
//! The page never reads the live database. A build:
//!
//! 1. Makes a fresh copy with silvermere's own schema (its migrations): a SQLite file beside
//!    the live one, or a PostgreSQL schema in the live database (`web_next`).
//! 2. Clones silvermere's tables into it ([`clone`]): every row, except the moderation
//!    tables and the event log, and with the account passwords, emails and suicide
//!    passwords left out.
//! 3. On PostgreSQL, clones each pack's own schema (its pack tables) beside it.
//! 4. Runs the packs over the world records as the server does at start, and writes the
//!    records they add or change with silvermere-db's own writers. Which pack made or
//!    changed each record, and the record before and after, go into the site's own tables
//!    (`web_origins`, `web_before`), with the packs (`web_packs`) and the build
//!    (`web_build`). The lairs the packs fill from their hooks, which no room record shows,
//!    go into `web_lairs`, and the spells they cast for monsters into `web_casts`.
//!    The names they give maps go into `web_maps`.
//! 5. Swaps the copy in for the last one: the file is renamed over it, or the schemas
//!    renamed in one transaction. A build that fails leaves the last one as it was.
//!
//! A pack that fails to run doesn't fail the build: the world is built without the packs,
//! and the error is kept in `web_build` for the page to show.

pub mod clone;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use silvermere_db::dialect::Dialect;
use silvermere_script::{Kind, Manifest, Record};
use sqlx::{AnyConnection, Connection};

use crate::packs::{Ran, Records};
use crate::{Error, Result};
use clone::{exec, ident, literal, qualified};

/// silvermere's tables the copy leaves empty: who was sanctioned or banned and by whom, IP
/// addresses, and the event log; and the migrations' own book-keeping.
const NOT_COPIED: [&str; 5] = [
    "_sqlx_migrations",
    "account_sanctions",
    "ip_bans",
    "realm_closed",
    "events",
];

/// Columns the copy never takes: what each holds instead.
const REDACTED: [(&str, &str, &str); 3] = [
    ("accounts", "password_hash", "''"),
    ("accounts", "email", "NULL"),
    ("characters", "suicpw", "''"),
];

/// The site's own tables, made in each copy (`{}`: its space).
const SITE_TABLES: [&str; 7] = [
    "CREATE TABLE {}.web_build (built_at BIGINT NOT NULL, source TEXT NOT NULL, scripts TEXT, \
     scripts_run BIGINT NOT NULL, new_names BIGINT NOT NULL, pack_error TEXT)",
    "CREATE TABLE {}.web_packs (load_order BIGINT NOT NULL, name TEXT NOT NULL, \
     version TEXT NOT NULL, description TEXT NOT NULL, depends TEXT NOT NULL, \
     schema_name TEXT, tables_copied BIGINT, error TEXT)",
    "CREATE TABLE {}.web_origins (seq BIGINT NOT NULL, kind TEXT NOT NULL, \"key\" TEXT NOT NULL, \
     pack TEXT, new BIGINT NOT NULL)",
    "CREATE TABLE {}.web_before (kind TEXT NOT NULL, \"key\" TEXT NOT NULL, \
     before TEXT, after TEXT NOT NULL)",
    // `monsters`: their numbers, comma separated
    "CREATE TABLE {}.web_lairs (map BIGINT NOT NULL, room BIGINT NOT NULL, \
     monsters TEXT NOT NULL, most BIGINT NOT NULL)",
    "CREATE TABLE {}.web_casts (seq BIGINT NOT NULL, monster BIGINT NOT NULL, \
     spell BIGINT NOT NULL, cast_when TEXT NOT NULL)",
    "CREATE TABLE {}.web_maps (map BIGINT PRIMARY KEY, name TEXT NOT NULL)",
];

/// Where the website database lives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// A SQLite file, built from the live SQLite file `live`.
    Sqlite { path: PathBuf, live: PathBuf },
    /// A schema in the live PostgreSQL database at `url`.
    Postgres { url: String, schema: String },
}

impl Target {
    /// The default for a live SQLite file: `<name>.web.db` beside it.
    pub fn beside(live: &Path) -> PathBuf {
        let stem = live
            .file_stem()
            .map_or_else(|| "silvermere".into(), |s| s.to_string_lossy().into_owned());
        live.with_file_name(format!("{stem}.web.db"))
    }

    /// The URL the page reads the built database with.
    pub fn url(&self) -> String {
        match self {
            Target::Sqlite { path, .. } => sqlite_url(path),
            Target::Postgres { url, schema } => schema_url(url, schema),
        }
    }

    /// Where it is, for showing (never a password).
    pub fn describe(&self) -> String {
        match self {
            Target::Sqlite { path, .. } => format!("sqlite {}", path.display()),
            Target::Postgres { schema, .. } => format!("postgres schema {schema}"),
        }
    }

    /// Whether a build is there to read.
    pub async fn exists(&self) -> Result<bool> {
        match self {
            Target::Sqlite { path, .. } => Ok(path.is_file()),
            Target::Postgres { url, schema } => {
                let mut c = connect(url).await?;
                let n = schema_exists(&mut c, schema).await?;
                c.close().await?;
                Ok(n)
            }
        }
    }

    fn dialect(&self) -> Dialect {
        match self {
            Target::Sqlite { .. } => Dialect::Sqlite,
            Target::Postgres { .. } => Dialect::Postgres,
        }
    }
}

/// What a build did.
#[derive(Debug, Default)]
pub struct Report {
    /// Rows copied from the live database, by table.
    pub copied: BTreeMap<String, u64>,
    /// The scripts run, when the packs ran.
    pub scripts_run: usize,
    /// The packs, in load order.
    pub packs: Vec<String>,
    /// Records the packs added and changed.
    pub added: usize,
    pub changed: usize,
    /// Pack tables copied (PostgreSQL).
    pub pack_tables: usize,
    /// Why the packs didn't run, when they didn't.
    pub pack_error: Option<String>,
    /// The packs named records `ids.lock` has no number for.
    pub new_names: bool,
}

impl Report {
    /// The build in a few lines.
    pub fn lines(&self) -> Vec<String> {
        let rows: u64 = self.copied.values().sum();
        let mut out = vec![format!(
            "{} tables ({rows} rows) copied from the live database",
            self.copied.len()
        )];
        match &self.pack_error {
            Some(e) => out.push(format!("the packs didn't run: {e}")),
            None if self.packs.is_empty() && self.scripts_run == 0 => {
                out.push("no packs (no scripts folder given)".into());
            }
            None => out.push(format!(
                "{} packs, {} scripts: {} records added, {} changed, {} pack tables copied",
                self.packs.len(),
                self.scripts_run,
                self.added,
                self.changed,
                self.pack_tables
            )),
        }
        if self.new_names {
            out.push(
                "warning: the packs name records ids.lock has no number for; their numbers \
                 here may not be the server's until it has started once"
                    .into(),
            );
        }
        out
    }
}

/// A SQLite URL for `path`, made when missing.
fn sqlite_url(path: &Path) -> String {
    format!("sqlite:{}", path.display().to_string().replace('\\', "/"))
}

/// `url` with `schema` first on the search path, in place of any `options` it had.
pub fn schema_url(url: &str, schema: &str) -> String {
    let (base, query) = url.split_once('?').unwrap_or((url, ""));
    let mut params: Vec<&str> = query
        .split('&')
        .filter(|p| !p.is_empty() && !p.starts_with("options="))
        .collect();
    let opt = format!("options=-c%20search_path%3D{schema}");
    params.push(&opt);
    format!("{base}?{}", params.join("&"))
}

async fn connect(url: &str) -> Result<AnyConnection> {
    sqlx::any::install_default_drivers();
    Ok(AnyConnection::connect(url).await?)
}

async fn schema_exists(conn: &mut AnyConnection, schema: &str) -> Result<bool> {
    let n: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT count(*) FROM pg_namespace WHERE nspname = {}",
        literal(schema)
    )))
    .fetch_one(conn)
    .await?;
    Ok(n > 0)
}

/// The schemas named `prefix__*`.
async fn schemas_under(conn: &mut AnyConnection, prefix: &str) -> Result<Vec<String>> {
    let pattern = format!("{}\\_\\_%", prefix.replace('_', "\\_"));
    Ok(sqlx::query_scalar::<_, String>(sqlx::AssertSqlSafe(format!(
        "SELECT nspname::text FROM pg_namespace WHERE nspname LIKE {} ORDER BY 1",
        literal(&pattern)
    )))
    .fetch_all(conn)
    .await?)
}

/// Builds the website database at `target` from its live database and, when given, the
/// packs in the server's scripts folder `scripts`; swaps it in when it's done. `source`
/// names the live database for the page.
pub async fn build(source: &str, target: &Target, scripts: Option<&Path>) -> Result<Report> {
    let mut report = Report::default();
    // 1. a fresh copy with silvermere's schema; `conn` reaches both it and the live database
    let (next_url, mut conn, from, to) = match target {
        Target::Sqlite { path, live } => {
            let next = next_path(path);
            remove_sqlite(&next)?;
            let url = sqlite_url(&next);
            let db = silvermere_db::pool::Db::connect_and_migrate(&url).await?;
            db.close().await;
            let mut conn = connect(&url).await?;
            exec(
                &mut conn,
                format!(
                    "ATTACH DATABASE {} AS live",
                    literal(&live.display().to_string())
                ),
            )
            .await?;
            (url, conn, "live".to_string(), "main".to_string())
        }
        Target::Postgres { url, schema } => {
            let next = format!("{schema}_next");
            let mut conn = connect(url).await?;
            let live: String = sqlx::query_scalar("SELECT current_schema()::text")
                .fetch_one(&mut conn)
                .await?;
            if live == *schema || live == next || live.starts_with(&format!("{schema}_")) {
                return Err(Error::Config(format!(
                    "the website schema `{schema}` would replace the live database's own \
                     (`{live}`): name another with [web] schema"
                )));
            }
            drop_schemas(&mut conn, &next).await?;
            exec(&mut conn, format!("CREATE SCHEMA {}", ident(&next))).await?;
            let next_url = schema_url(url, &next);
            let db = silvermere_db::pool::Db::connect_and_migrate(&next_url).await?;
            db.close().await;
            (next_url, conn, live, next)
        }
    };
    let dialect = target.dialect();

    // 2. silvermere's tables. The game may be writing them: everything taken from the live
    // database is read in one transaction, from one snapshot, so a row never comes without
    // the ones it refers to
    exec(
        &mut conn,
        match dialect {
            Dialect::Sqlite => "BEGIN".into(),
            Dialect::Postgres => "BEGIN ISOLATION LEVEL REPEATABLE READ".into(),
        },
    )
    .await?;
    let src = clone::reflect(&mut conn, dialect, &from).await?;
    let dst = clone::reflect(&mut conn, dialect, &to).await?;
    let redact: BTreeMap<(&str, &str), &str> =
        REDACTED.iter().map(|(t, c, e)| ((*t, *c), *e)).collect();
    let copied: BTreeMap<String, clone::TableDef> = dst
        .into_iter()
        .filter(|(n, _)| !NOT_COPIED.contains(&n.as_str()))
        .collect();
    for name in clone::fk_order(&copied, &to) {
        let (Some(s), Some(d)) = (src.get(&name), copied.get(&name)) else {
            continue;
        };
        let n = clone::copy(&mut conn, (&from, s), (&to, d), &redact).await?;
        if dialect == Dialect::Postgres {
            clone::advance_sequences(&mut conn, &to, d).await?;
        }
        report.copied.insert(name, n);
    }

    // 3. each pack's own tables (PostgreSQL), in the same snapshot. Packs that can't be read
    // are reported when they're run
    let packs: Vec<Manifest> = scripts
        .and_then(|dir| silvermere_script::read_packs(dir).ok())
        .unwrap_or_default();
    let mut pack_rows: Vec<PackRow> = Vec::new();
    for (i, m) in packs.iter().enumerate() {
        let mut row = PackRow {
            order: i as i64,
            name: m.name.clone(),
            version: m.version.clone(),
            description: m.description.clone(),
            depends: m
                .depends
                .iter()
                .map(|d| d.name().to_string())
                .collect::<Vec<_>>()
                .join(" "),
            schema: None,
            tables: None,
            error: None,
        };
        if let (Target::Postgres { schema, .. }, Some(t)) = (target, &m.tables) {
            row.schema = Some(t.schema_name.clone());
            let into = format!("{schema}_next__{}", t.schema_name);
            // a pack whose tables can't be copied loses only its own
            exec(&mut conn, "SAVEPOINT pack".into()).await?;
            match clone_pack_schema(&mut conn, &t.schema_name, &into, (&from, &to)).await {
                Ok(n) => {
                    report.pack_tables += n;
                    row.tables = Some(n as i64);
                }
                Err(e) => {
                    exec(&mut conn, "ROLLBACK TO SAVEPOINT pack".into()).await?;
                    row.error = Some(e.to_string());
                }
            }
        }
        pack_rows.push(row);
    }
    exec(&mut conn, "COMMIT".into()).await?;

    for sql in SITE_TABLES {
        exec(&mut conn, sql.replacen("{}", &ident(&to), 1)).await?;
    }

    // 4. the packs over the world records
    let mut ran: Option<(Ran, Records, Records)> = None;
    if let Some(dir) = scripts {
        let db = silvermere_db::pool::Db::connect(&next_url).await?;
        let stock = Records::read(&db).await?;
        db.close().await;
        let mut w = stock.clone();
        match crate::packs::run(dir, &mut w) {
            Ok(r) => ran = Some((r, stock, w)),
            Err(e) => report.pack_error = Some(e.to_string()),
        }
    }

    report.packs = packs.iter().map(|m| m.name.clone()).collect();

    // the packs' records, and where they came from
    let mut origins: Vec<(String, String, Option<String>, bool)> = Vec::new();
    let mut befores: Vec<(String, String, Option<String>, String)> = Vec::new();
    if let Some((r, stock, after)) = &ran {
        report.scripts_run = r.scripts;
        report.new_names = r.new_names;
        let db = silvermere_db::pool::Db::connect(&next_url).await?;
        let mut done: BTreeSet<&Record> = BTreeSet::new();
        for o in &r.defs.origins {
            let (kind, key) = record_key(&o.record);
            origins.push((kind.clone(), key.clone(), o.pack.clone(), o.new));
            if !done.insert(&o.record) {
                continue;
            }
            if let Some((before, now)) = write_record(&db, &o.record, r, stock, after).await? {
                if before.is_none() {
                    report.added += 1;
                } else {
                    report.changed += 1;
                }
                befores.push((kind, key, before, now));
            }
        }
        db.close().await;
    }

    // the site's tables
    let built_at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "INSERT INTO {} VALUES ($1, $2, $3, $4, $5, $6)",
        qualified(&to, "web_build")
    )))
    .bind(built_at)
    .bind(source.to_string())
    .bind(scripts.map(|p| p.display().to_string()))
    .bind(report.scripts_run as i64)
    .bind(i64::from(report.new_names))
    .bind(report.pack_error.clone())
    .execute(&mut conn)
    .await?;
    for p in &pack_rows {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "INSERT INTO {} VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
            qualified(&to, "web_packs")
        )))
        .bind(p.order)
        .bind(p.name.clone())
        .bind(p.version.clone())
        .bind(p.description.clone())
        .bind(p.depends.clone())
        .bind(p.schema.clone())
        .bind(p.tables)
        .bind(p.error.clone())
        .execute(&mut conn)
        .await?;
    }
    for (seq, (kind, key, pack, new)) in origins.iter().enumerate() {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "INSERT INTO {} VALUES ($1, $2, $3, $4, $5)",
            qualified(&to, "web_origins")
        )))
        .bind(seq as i64)
        .bind(kind.clone())
        .bind(key.clone())
        .bind(pack.clone())
        .bind(i64::from(*new))
        .execute(&mut conn)
        .await?;
    }
    let lairs = ran
        .as_ref()
        .map(|(r, ..)| crate::packs::scripted_lairs(&r.defs))
        .unwrap_or_default();
    for ((map, room), (monsters, most)) in &lairs {
        let list: Vec<String> = monsters.iter().map(i64::to_string).collect();
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "INSERT INTO {} VALUES ($1, $2, $3, $4)",
            qualified(&to, "web_lairs")
        )))
        .bind(*map)
        .bind(*room)
        .bind(list.join(","))
        .bind(*most)
        .execute(&mut conn)
        .await?;
    }
    let casts = ran.as_ref().map_or(&[][..], |(r, ..)| &r.defs.casts);
    for (seq, c) in (0i64..).zip(casts) {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "INSERT INTO {} VALUES ($1, $2, $3, $4)",
            qualified(&to, "web_casts")
        )))
        .bind(seq)
        .bind(c.monster)
        .bind(c.spell)
        .bind(&c.when)
        .execute(&mut conn)
        .await?;
    }
    for (map, name) in ran.iter().flat_map(|(r, ..)| &r.defs.maps) {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "INSERT INTO {} VALUES ($1, $2)",
            qualified(&to, "web_maps")
        )))
        .bind(i64::from(*map))
        .bind(name)
        .execute(&mut conn)
        .await?;
    }
    for (kind, key, before, after) in &befores {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "INSERT INTO {} VALUES ($1, $2, $3, $4)",
            qualified(&to, "web_before")
        )))
        .bind(kind.clone())
        .bind(key.clone())
        .bind(before.clone())
        .bind(after.clone())
        .execute(&mut conn)
        .await?;
    }

    // 5. the swap
    match target {
        Target::Sqlite { path, .. } => {
            exec(&mut conn, "DETACH DATABASE live".into()).await?;
            // one file, no write-ahead log, so the rename moves all of it
            exec(&mut conn, "PRAGMA journal_mode = DELETE".into()).await?;
            conn.close().await?;
            // the last build goes only when this one takes its place
            remove_files(path, &SIDECARS)?;
            std::fs::rename(next_path(path), path).map_err(|e| {
                Error::Invalid(format!("putting the new build at {}: {e}", path.display()))
            })?;
        }
        Target::Postgres { schema, .. } => {
            swap_schemas(&mut conn, &format!("{schema}_next"), schema).await?;
            conn.close().await?;
        }
    }
    Ok(report)
}

struct PackRow {
    order: i64,
    name: String,
    version: String,
    description: String,
    depends: String,
    schema: Option<String>,
    tables: Option<i64>,
    error: Option<String>,
}

/// `kind` and `key` as the site's tables write them: `item`/`12`, `room`/`2/14`,
/// `help`/`the words`.
pub fn record_key(r: &Record) -> (String, String) {
    match r {
        Record::Numbered(kind, n) => (kind.word().to_string(), n.to_string()),
        Record::Room(map, room) => ("room".into(), format!("{map}/{room}")),
        Record::Help(words) => ("help".into(), words.clone()),
    }
}

fn json<T: serde::Serialize>(v: &T) -> String {
    serde_json::to_string(v).unwrap_or_default()
}

/// Writes the record the packs left into the copy, through `db`, which reaches only the
/// copy: (before, after) as JSON, `before` `None`
/// for a record they made. `None` when there's nothing to write.
async fn write_record(
    db: &silvermere_db::pool::Db,
    rec: &Record,
    ran: &Ran,
    stock: &Records,
    after: &Records,
) -> Result<Option<(Option<String>, String)>> {
    fn pair<T: serde::Serialize + Clone>(
        before: &[T],
        after: &[T],
        is: impl Fn(&T) -> bool,
    ) -> Option<(Option<String>, T)> {
        let now = after.iter().find(|x| is(x))?.clone();
        Some((before.iter().find(|x| is(x)).map(json), now))
    }
    let out = match rec {
        Record::Numbered(Kind::Class, n) => match pair(&stock.classes, &after.classes, |x| {
            i64::from(x.number.0) == *n
        }) {
            Some((b, x)) => {
                db.classes().put(&x).await?;
                Some((b, json(&x)))
            }
            None => None,
        },
        Record::Numbered(Kind::Race, n) => {
            match pair(&stock.races, &after.races, |x| i64::from(x.number.0) == *n) {
                Some((b, x)) => {
                    db.races().put(&x).await?;
                    Some((b, json(&x)))
                }
                None => None,
            }
        }
        Record::Numbered(Kind::Item, n) => {
            match pair(&stock.items, &after.items, |x| i64::from(x.number.0) == *n) {
                Some((b, x)) => {
                    db.items().put(&x).await?;
                    Some((b, json(&x)))
                }
                None => None,
            }
        }
        Record::Numbered(Kind::Shop, n) => {
            match pair(&stock.shops, &after.shops, |x| i64::from(x.number.0) == *n) {
                Some((b, x)) => {
                    db.shops().put(&x).await?;
                    Some((b, json(&x)))
                }
                None => None,
            }
        }
        Record::Numbered(Kind::Spell, n) => match pair(&stock.spells, &after.spells, |x| {
            i64::from(x.number.0) == *n
        }) {
            Some((b, x)) => {
                db.spells().put(&x).await?;
                Some((b, json(&x)))
            }
            None => None,
        },
        Record::Numbered(Kind::Monster, n) => match pair(&stock.monsters, &after.monsters, |x| {
            i64::from(x.number.0) == *n
        }) {
            Some((b, x)) => {
                db.monsters().put(&x).await?;
                Some((b, json(&x)))
            }
            None => None,
        },
        Record::Numbered(Kind::Message, n) => match pair(&stock.messages, &after.messages, |x| {
            i64::from(x.number.0) == *n
        }) {
            Some((b, x)) => {
                db.messages().put(&x).await?;
                Some((b, json(&x)))
            }
            None => None,
        },
        Record::Numbered(Kind::Text, n) => {
            let of = |v: &[silvermere_types::records::TextBlock]| -> Vec<silvermere_types::records::TextBlock> {
                v.iter().filter(|t| i64::from(t.number.0) == *n).cloned().collect()
            };
            let (before, now) = (of(&stock.text_blocks), of(&after.text_blocks));
            if now.is_empty() {
                None
            } else {
                // a block's parts are rewritten whole: a shorter text leaves none behind
                sqlx::query("DELETE FROM text_blocks WHERE number = $1")
                    .bind(*n)
                    .execute(&db.pool())
                    .await?;
                for part in &now {
                    db.text_blocks().put(part).await?;
                }
                Some(((!before.is_empty()).then(|| json(&before)), json(&now)))
            }
        }
        Record::Room(map, room) => match pair(&stock.rooms, &after.rooms, |x| {
            (x.key.map.0, x.key.room.0) == (*map, *room)
        }) {
            Some((b, x)) => {
                db.rooms().put_content(&x).await?;
                Some((b, json(&x)))
            }
            None => None,
        },
        Record::Help(words) => {
            let text = ran
                .defs
                .help
                .iter()
                .rev()
                .find(|h| &h.words == words)
                .map(|h| h.text.clone());
            match text {
                Some(text) => {
                    sqlx::query(
                        "INSERT INTO help_topics (id, words, text) \
                         SELECT COALESCE(MAX(id), 0) + 1, $1, $2 FROM help_topics",
                    )
                    .bind(words.clone())
                    .bind(text.clone())
                    .execute(&db.pool())
                    .await?;
                    Some((
                        None,
                        json(&serde_json::json!({"words": words, "text": text})),
                    ))
                }
                None => None,
            }
        }
        // kinds no definition makes
        Record::Numbered(..) => None,
    };
    Ok(out)
}

/// Clones the pack schema `schema` into a new schema `into`; foreign keys to silvermere's
/// tables (`silvermere.0`) point at the copy's (`silvermere.1`). The tables copied.
async fn clone_pack_schema(
    conn: &mut AnyConnection,
    schema: &str,
    into: &str,
    silvermere: (&str, &str),
) -> Result<usize> {
    if !schema_exists(conn, schema).await? {
        return Ok(0);
    }
    let tables = clone::reflect(conn, Dialect::Postgres, schema).await?;
    exec(conn, format!("CREATE SCHEMA {}", ident(into))).await?;
    let spaces: BTreeMap<String, String> = [
        (schema.to_string(), into.to_string()),
        (silvermere.0.to_string(), silvermere.1.to_string()),
    ]
    .into_iter()
    .collect();
    let none = BTreeMap::new();
    let order = clone::fk_order(&tables, schema);
    for name in &order {
        clone::create(conn, into, &tables[name], &spaces).await?;
    }
    for name in &order {
        let t = &tables[name];
        clone::copy(conn, (schema, t), (into, t), &none).await?;
    }
    Ok(order.len())
}

/// Drops `schema` and its pack schemas (`schema__*`).
async fn drop_schemas(conn: &mut AnyConnection, schema: &str) -> Result<()> {
    for s in schemas_under(conn, schema).await? {
        exec(conn, format!("DROP SCHEMA {} CASCADE", ident(&s))).await?;
    }
    exec(
        conn,
        format!("DROP SCHEMA IF EXISTS {} CASCADE", ident(schema)),
    )
    .await?;
    Ok(())
}

/// Puts `next` and its pack schemas in place of `live` and its, in one transaction.
async fn swap_schemas(conn: &mut AnyConnection, next: &str, live: &str) -> Result<()> {
    let mut tx = conn.begin().await?;
    drop_schemas(&mut tx, live).await?;
    for s in schemas_under(&mut tx, next).await? {
        let rest = &s[next.len()..];
        exec(
            &mut tx,
            format!(
                "ALTER SCHEMA {} RENAME TO {}",
                ident(&s),
                ident(&format!("{live}{rest}"))
            ),
        )
        .await?;
    }
    exec(
        &mut tx,
        format!("ALTER SCHEMA {} RENAME TO {}", ident(next), ident(live)),
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

/// The file a SQLite build is made in before it's swapped in.
fn next_path(path: &Path) -> PathBuf {
    let mut p = path.as_os_str().to_owned();
    p.push(".next");
    PathBuf::from(p)
}

/// What SQLite keeps beside a file: its journal, write-ahead log and shared memory.
const SIDECARS: [&str; 3] = ["-journal", "-wal", "-shm"];

/// Removes a SQLite file and what's beside it, if there.
fn remove_sqlite(path: &Path) -> Result<()> {
    remove_files(path, &[""])?;
    remove_files(path, &SIDECARS)
}

/// Removes the files named `path` with each of `suffixes`, if there.
fn remove_files(path: &Path, suffixes: &[&str]) -> Result<()> {
    for suffix in suffixes {
        let mut p = path.as_os_str().to_owned();
        p.push(suffix);
        match std::fs::remove_file(PathBuf::from(&p)) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                return Err(Error::Invalid(format!(
                    "removing {}: {e}",
                    PathBuf::from(p).display()
                )));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_search_path_replaces_the_one_a_url_had() {
        assert_eq!(
            schema_url("postgres://u@h/db", "web"),
            "postgres://u@h/db?options=-c%20search_path%3Dweb"
        );
        assert_eq!(
            schema_url(
                "postgres://u@h/db?sslmode=disable&options=-c%20search_path%3Dt_1",
                "web"
            ),
            "postgres://u@h/db?sslmode=disable&options=-c%20search_path%3Dweb"
        );
    }

    #[test]
    fn records_are_keyed_for_the_site() {
        assert_eq!(
            record_key(&Record::Numbered(Kind::Item, 12)),
            ("item".into(), "12".into())
        );
        assert_eq!(
            record_key(&Record::Room(2, 14)),
            ("room".into(), "2/14".into())
        );
        assert_eq!(
            record_key(&Record::Help("camp tents".into())),
            ("help".into(), "camp tents".into())
        );
    }

    #[test]
    fn a_build_is_beside_the_live_file() {
        assert_eq!(
            Target::beside(Path::new("/srv/data/silvermere.db")),
            Path::new("/srv/data/silvermere.web.db")
        );
        assert_eq!(
            next_path(Path::new("/srv/data/silvermere.web.db")),
            Path::new("/srv/data/silvermere.web.db.next")
        );
    }
}
