//! Reflection and copying of tables from one database space to another.
//!
//! A space is a PostgreSQL schema, or a SQLite database as a connection sees it (`main`, or
//! one attached with `ATTACH DATABASE ... AS name`). Both spaces are reached through one
//! connection, so a table is copied with a single `INSERT ... SELECT`, its rows never
//! leaving the database.
//!
//! [`reflect`] reads a space's tables: their columns (with their declared types, NOT NULL
//! and defaults), primary keys and foreign keys. [`copy`] fills tables that already exist
//! in the target from the same tables in the source, column by column where both have the
//! column; [`create`] makes a table in the target from its reflection first (a pack's own
//! tables, which no migration makes). Tables are copied in foreign-key order
//! ([`fk_order`]), so the target's constraints hold as each row arrives.

use std::collections::{BTreeMap, BTreeSet};

use sqlx::{AnyConnection, AssertSqlSafe, Row};

use crate::Result;
use silvermere_db::dialect::Dialect;

/// A column as reflected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column {
    pub name: String,
    /// The declared type, as the database writes it (`integer`, `character varying(40)`).
    pub sql_type: String,
    pub not_null: bool,
    /// The default expression, if any.
    pub default: Option<String>,
}

/// A foreign key: `columns` of this table refer to `to` of `table` in `space`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForeignKey {
    pub columns: Vec<String>,
    /// The space of the table referred to (the same space as the table, on SQLite).
    pub space: String,
    pub table: String,
    pub to: Vec<String>,
}

/// A table as reflected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableDef {
    pub name: String,
    pub columns: Vec<Column>,
    pub primary_key: Vec<String>,
    pub foreign_keys: Vec<ForeignKey>,
}

impl TableDef {
    /// The column named `name`.
    pub fn column(&self, name: &str) -> Option<&Column> {
        self.columns.iter().find(|c| c.name == name)
    }
}

/// `name` as a quoted identifier.
pub fn ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// `space.table`, quoted.
pub fn qualified(space: &str, table: &str) -> String {
    format!("{}.{}", ident(space), ident(table))
}

/// `text` as a quoted SQL string literal.
pub fn literal(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

async fn rows(conn: &mut AnyConnection, sql: String) -> Result<Vec<sqlx::any::AnyRow>> {
    Ok(sqlx::query(AssertSqlSafe(sql)).fetch_all(conn).await?)
}

/// Runs one statement.
pub async fn exec(conn: &mut AnyConnection, sql: String) -> Result<u64> {
    Ok(sqlx::query(AssertSqlSafe(sql))
        .execute(conn)
        .await?
        .rows_affected())
}

/// A text column of a reflection query, `""` for NULL.
fn text(r: &sqlx::any::AnyRow, i: usize) -> String {
    r.try_get::<Option<String>, _>(i)
        .ok()
        .flatten()
        .unwrap_or_default()
}

/// An integer column of a reflection query (a boolean as 0 or 1), 0 for NULL.
fn int(r: &sqlx::any::AnyRow, i: usize) -> i64 {
    if let Ok(v) = r.try_get::<Option<i64>, _>(i) {
        return v.unwrap_or(0);
    }
    r.try_get::<Option<bool>, _>(i)
        .ok()
        .flatten()
        .map_or(0, i64::from)
}

/// Every table of `space`, by name.
pub async fn reflect(
    conn: &mut AnyConnection,
    dialect: Dialect,
    space: &str,
) -> Result<BTreeMap<String, TableDef>> {
    match dialect {
        Dialect::Sqlite => reflect_sqlite(conn, space).await,
        Dialect::Postgres => reflect_postgres(conn, space).await,
    }
}

async fn reflect_sqlite(
    conn: &mut AnyConnection,
    space: &str,
) -> Result<BTreeMap<String, TableDef>> {
    let names: Vec<String> = rows(
        conn,
        format!(
            "SELECT name FROM {}.sqlite_master WHERE type = 'table' \
             AND name NOT LIKE 'sqlite_%' ORDER BY name",
            ident(space)
        ),
    )
    .await?
    .iter()
    .map(|r| text(r, 0))
    .collect();
    let mut out = BTreeMap::new();
    for name in names {
        // cid, name, type, notnull, dflt_value, pk
        let cols = rows(
            conn,
            format!(
                "SELECT name, type, \"notnull\", dflt_value, pk FROM pragma_table_info({}, {})",
                literal(&name),
                literal(space)
            ),
        )
        .await?;
        let mut pk: Vec<(i64, String)> = Vec::new();
        let columns = cols
            .iter()
            .map(|r| {
                let n = text(r, 0);
                let at = int(r, 4);
                if at > 0 {
                    pk.push((at, n.clone()));
                }
                let default = text(r, 3);
                Column {
                    name: n,
                    sql_type: text(r, 1),
                    not_null: int(r, 2) != 0,
                    default: (!default.is_empty()).then_some(default),
                }
            })
            .collect();
        pk.sort();
        // id, seq, table, from, to
        let fks = rows(
            conn,
            format!(
                "SELECT id, seq, \"table\", \"from\", \"to\" FROM pragma_foreign_key_list({}, {}) \
                 ORDER BY id, seq",
                literal(&name),
                literal(space)
            ),
        )
        .await?;
        let mut by_id: BTreeMap<i64, ForeignKey> = BTreeMap::new();
        for r in &fks {
            let fk = by_id.entry(int(r, 0)).or_insert_with(|| ForeignKey {
                columns: Vec::new(),
                space: space.to_string(),
                table: text(r, 2),
                to: Vec::new(),
            });
            fk.columns.push(text(r, 3));
            fk.to.push(text(r, 4));
        }
        out.insert(
            name.clone(),
            TableDef {
                name,
                columns,
                primary_key: pk.into_iter().map(|(_, n)| n).collect(),
                foreign_keys: by_id.into_values().collect(),
            },
        );
    }
    Ok(out)
}

async fn reflect_postgres(
    conn: &mut AnyConnection,
    space: &str,
) -> Result<BTreeMap<String, TableDef>> {
    let s = literal(space);
    let names: Vec<String> = rows(
        conn,
        format!(
            "SELECT c.relname::text FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace \
             WHERE n.nspname = {s} AND c.relkind IN ('r', 'p') ORDER BY 1"
        ),
    )
    .await?
    .iter()
    .map(|r| text(r, 0))
    .collect();
    let mut out = BTreeMap::new();
    for name in names {
        let rel = literal(&qualified(space, &name));
        let columns = rows(
            conn,
            format!(
                "SELECT a.attname::text, format_type(a.atttypid, a.atttypmod)::text, \
                 a.attnotnull::int, pg_get_expr(d.adbin, d.adrelid)::text \
                 FROM pg_attribute a LEFT JOIN pg_attrdef d \
                 ON d.adrelid = a.attrelid AND d.adnum = a.attnum \
                 WHERE a.attrelid = {rel}::regclass AND a.attnum > 0 AND NOT a.attisdropped \
                 ORDER BY a.attnum"
            ),
        )
        .await?
        .iter()
        .map(|r| {
            let default = text(r, 3);
            Column {
                name: text(r, 0),
                sql_type: text(r, 1),
                not_null: int(r, 2) != 0,
                default: (!default.is_empty()).then_some(default),
            }
        })
        .collect();
        let primary_key = rows(
            conn,
            format!(
                "SELECT a.attname::text FROM pg_index i JOIN pg_attribute a \
                 ON a.attrelid = i.indrelid AND a.attnum = ANY(i.indkey) \
                 WHERE i.indrelid = {rel}::regclass AND i.indisprimary \
                 ORDER BY array_position(i.indkey, a.attnum)"
            ),
        )
        .await?
        .iter()
        .map(|r| text(r, 0))
        .collect();
        let list = |rel: &str, keys: &str| {
            format!(
                "array_to_string(ARRAY(SELECT attname::text FROM pg_attribute \
                 WHERE attrelid = {rel} AND attnum = ANY({keys}) \
                 ORDER BY array_position({keys}, attnum)), ',')"
            )
        };
        let foreign_keys = rows(
            conn,
            format!(
                "SELECT fn.nspname::text, fc.relname::text, {}, {} \
                 FROM pg_constraint con JOIN pg_class fc ON fc.oid = con.confrelid \
                 JOIN pg_namespace fn ON fn.oid = fc.relnamespace \
                 WHERE con.contype = 'f' AND con.conrelid = {rel}::regclass ORDER BY con.conname",
                list("con.conrelid", "con.conkey"),
                list("con.confrelid", "con.confkey"),
            ),
        )
        .await?
        .iter()
        .map(|r| ForeignKey {
            space: text(r, 0),
            table: text(r, 1),
            columns: text(r, 2).split(',').map(str::to_string).collect(),
            to: text(r, 3).split(',').map(str::to_string).collect(),
        })
        .collect();
        out.insert(
            name.clone(),
            TableDef {
                name,
                columns,
                primary_key,
                foreign_keys,
            },
        );
    }
    Ok(out)
}

/// The tables of `tables` in an order where each comes after the tables of the same space
/// its foreign keys refer to (references outside the set, and a table's references to
/// itself, don't count). Ties, and tables in a cycle, go by name.
pub fn fk_order(tables: &BTreeMap<String, TableDef>, space: &str) -> Vec<String> {
    let deps: BTreeMap<&str, BTreeSet<&str>> = tables
        .values()
        .map(|t| {
            let on = t
                .foreign_keys
                .iter()
                .filter(|fk| fk.space == space && fk.table != t.name)
                .filter(|fk| tables.contains_key(&fk.table))
                .map(|fk| fk.table.as_str())
                .collect();
            (t.name.as_str(), on)
        })
        .collect();
    let mut done: BTreeSet<&str> = BTreeSet::new();
    let mut out = Vec::new();
    while out.len() < deps.len() {
        let ready: Vec<&str> = deps
            .iter()
            .filter(|(n, on)| !done.contains(*n) && on.iter().all(|d| done.contains(d)))
            .map(|(n, _)| *n)
            .collect();
        // a cycle: take the first left, by name
        let next = if ready.is_empty() {
            deps.keys()
                .filter(|n| !done.contains(*n))
                .take(1)
                .copied()
                .collect()
        } else {
            ready
        };
        for n in next {
            done.insert(n);
            out.push(n.to_string());
        }
    }
    out
}

/// What a copy puts in a column in place of the source's value: a SQL expression.
pub type Redactions<'a> = &'a BTreeMap<(&'a str, &'a str), &'a str>;

/// Copies the rows of `table` from `from` into the same table in `to`, in the columns both
/// have; a column in `redact` takes its expression instead. The rows copied.
pub async fn copy(
    conn: &mut AnyConnection,
    from: (&str, &TableDef),
    to: (&str, &TableDef),
    redact: Redactions<'_>,
) -> Result<u64> {
    let (from_space, src) = from;
    let (to_space, dst) = to;
    let cols: Vec<&Column> = dst
        .columns
        .iter()
        .filter(|c| src.column(&c.name).is_some())
        .collect();
    if cols.is_empty() {
        return Ok(0);
    }
    let names: Vec<String> = cols.iter().map(|c| ident(&c.name)).collect();
    let values: Vec<String> = cols
        .iter()
        .map(
            |c| match redact.get(&(dst.name.as_str(), c.name.as_str())) {
                Some(expr) => (*expr).to_string(),
                None => ident(&c.name),
            },
        )
        .collect();
    exec(
        conn,
        format!(
            "INSERT INTO {} ({}) SELECT {} FROM {}",
            qualified(to_space, &dst.name),
            names.join(", "),
            values.join(", "),
            qualified(from_space, &src.name)
        ),
    )
    .await
}

/// Moves each sequence that numbers a column of `table` past the rows [`copy`] put there:
/// they came with their own numbers, and the next row added must not get one of those.
/// PostgreSQL only: SQLite's AUTOINCREMENT already goes by the largest there.
pub async fn advance_sequences(
    conn: &mut AnyConnection,
    space: &str,
    table: &TableDef,
) -> Result<()> {
    let name = qualified(space, &table.name);
    for c in &table.columns {
        if !c.default.as_deref().is_some_and(|d| d.contains("nextval(")) {
            continue;
        }
        exec(
            conn,
            format!(
                "SELECT setval(pg_get_serial_sequence({}, {}), \
                 (SELECT COALESCE(MAX({}), 0) + 1 FROM {name}), false)",
                literal(&name),
                literal(&c.name),
                ident(&c.name),
            ),
        )
        .await?;
    }
    Ok(())
}

/// Makes `table` in `space` from its reflection: its columns, primary key, and its foreign
/// keys with each referred space renamed by `spaces` (one not in it is left out). A default
/// that draws from a sequence (`nextval(...)`) is left out: the copy is read, never added to.
pub async fn create(
    conn: &mut AnyConnection,
    space: &str,
    table: &TableDef,
    spaces: &BTreeMap<String, String>,
) -> Result<()> {
    let mut parts: Vec<String> = table
        .columns
        .iter()
        .map(|c| {
            let mut p = format!("{} {}", ident(&c.name), c.sql_type);
            if c.not_null {
                p.push_str(" NOT NULL");
            }
            if let Some(d) = c.default.as_deref().filter(|d| !d.contains("nextval(")) {
                p.push_str(&format!(" DEFAULT {d}"));
            }
            p
        })
        .collect();
    let list = |v: &[String]| v.iter().map(|c| ident(c)).collect::<Vec<_>>().join(", ");
    if !table.primary_key.is_empty() {
        parts.push(format!("PRIMARY KEY ({})", list(&table.primary_key)));
    }
    for fk in &table.foreign_keys {
        if let Some(to) = spaces.get(&fk.space) {
            parts.push(format!(
                "FOREIGN KEY ({}) REFERENCES {} ({})",
                list(&fk.columns),
                qualified(to, &fk.table),
                list(&fk.to)
            ));
        }
    }
    exec(
        conn,
        format!(
            "CREATE TABLE {} ({})",
            qualified(space, &table.name),
            parts.join(", ")
        ),
    )
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(name: &str, refs: &[&str]) -> TableDef {
        TableDef {
            name: name.into(),
            columns: Vec::new(),
            primary_key: Vec::new(),
            foreign_keys: refs
                .iter()
                .map(|t| ForeignKey {
                    columns: vec!["x".into()],
                    space: "s".into(),
                    table: (*t).into(),
                    to: vec!["id".into()],
                })
                .collect(),
        }
    }

    #[test]
    fn foreign_keys_order_the_tables_and_a_cycle_goes_by_name() {
        let mut t = BTreeMap::new();
        for d in [
            table("characters", &["accounts", "characters"]),
            table("accounts", &[]),
            table("inventory", &["characters", "items"]),
            table("items", &[]),
            table("elsewhere", &["not_copied"]),
        ] {
            t.insert(d.name.clone(), d);
        }
        assert_eq!(
            fk_order(&t, "s"),
            ["accounts", "elsewhere", "items", "characters", "inventory"]
        );
        let mut c = BTreeMap::new();
        for d in [table("a", &["b"]), table("b", &["a"])] {
            c.insert(d.name.clone(), d);
        }
        assert_eq!(fk_order(&c, "s"), ["a", "b"]);
    }

    #[test]
    fn names_and_text_are_quoted() {
        assert_eq!(qualified("web next", "a\"b"), "\"web next\".\"a\"\"b\"");
        assert_eq!(literal("it's"), "'it''s'");
    }
}
