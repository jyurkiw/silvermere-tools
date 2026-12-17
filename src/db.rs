//! The database: silvermere-db's pool, and small helpers for portable queries.
//!
//! Queries are written once for both backends: `$1` placeholders, and `lower()` on both
//! sides wherever text is compared without case.

use sqlx::any::AnyRow;
use sqlx::{AssertSqlSafe, Row};

use crate::Result;

/// A value bound to a placeholder.
#[derive(Debug, Clone)]
pub enum Arg {
    Int(i64),
    Text(String),
}

impl From<i64> for Arg {
    fn from(v: i64) -> Self {
        Arg::Int(v)
    }
}
impl From<&str> for Arg {
    fn from(v: &str) -> Self {
        Arg::Text(v.to_string())
    }
}
impl From<String> for Arg {
    fn from(v: String) -> Self {
        Arg::Text(v)
    }
}

/// An open database.
pub struct Db {
    inner: silvermere_db::pool::Db,
}

fn query(
    sql: &str,
    args: &[Arg],
) -> sqlx::query::Query<'static, sqlx::Any, sqlx::any::AnyArguments> {
    let mut q = sqlx::query(AssertSqlSafe(sql.to_string()));
    for a in args {
        q = match a {
            Arg::Int(v) => q.bind(*v),
            Arg::Text(v) => q.bind(v.clone()),
        };
    }
    q
}

impl Db {
    /// Opens `url`.
    pub async fn open(url: &str) -> Result<Self> {
        Ok(Self {
            inner: silvermere_db::pool::Db::connect(url).await?,
        })
    }

    /// silvermere-db's own handle, for its repositories (whole records rather than rows).
    pub fn repos(&self) -> &silvermere_db::pool::Db {
        &self.inner
    }

    /// The rows of a query.
    pub async fn rows(&self, sql: &str, args: &[Arg]) -> Result<Vec<AnyRow>> {
        Ok(query(sql, args).fetch_all(&self.inner.pool()).await?)
    }

    /// The first row of a query, if any.
    pub async fn row(&self, sql: &str, args: &[Arg]) -> Result<Option<AnyRow>> {
        Ok(query(sql, args).fetch_optional(&self.inner.pool()).await?)
    }

    /// Runs a statement; the rows it changed.
    pub async fn exec(&self, sql: &str, args: &[Arg]) -> Result<u64> {
        Ok(query(sql, args)
            .execute(&self.inner.pool())
            .await?
            .rows_affected())
    }

    /// Starts a transaction: everything done through it is kept only by [`Tx::commit`].
    pub async fn begin(&self) -> Result<Tx> {
        Ok(Tx {
            tx: self.inner.pool().begin().await?,
        })
    }

    /// Closes the pool.
    pub async fn close(&self) {
        self.inner.close().await;
    }
}

/// An integer column.
pub fn int(row: &AnyRow, col: &str) -> Result<i64> {
    Ok(row.try_get::<i64, _>(col)?)
}

/// A text column.
pub fn text(row: &AnyRow, col: &str) -> Result<String> {
    Ok(row.try_get::<String, _>(col)?)
}

/// A transaction.
pub struct Tx {
    tx: sqlx::Transaction<'static, sqlx::Any>,
}

impl Tx {
    /// The rows of a query.
    pub async fn rows(&mut self, sql: &str, args: &[Arg]) -> Result<Vec<AnyRow>> {
        Ok(query(sql, args).fetch_all(&mut *self.tx).await?)
    }

    /// The first row of a query, if any.
    pub async fn row(&mut self, sql: &str, args: &[Arg]) -> Result<Option<AnyRow>> {
        Ok(query(sql, args).fetch_optional(&mut *self.tx).await?)
    }

    /// Runs a statement; the rows it changed.
    pub async fn exec(&mut self, sql: &str, args: &[Arg]) -> Result<u64> {
        Ok(query(sql, args)
            .execute(&mut *self.tx)
            .await?
            .rows_affected())
    }

    /// Keeps what was done.
    pub async fn commit(self) -> Result<()> {
        Ok(self.tx.commit().await?)
    }
}
