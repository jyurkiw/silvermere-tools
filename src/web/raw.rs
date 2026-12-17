//! Whole tables read into memory, column by column as stored.
//!
//! The web page works from a snapshot of the world, so each table it needs is read once with
//! `SELECT *` into a [`Table`]: its column names and its rows as JSON values. A row keeps
//! every column, so a detail page can show the record as stored (its "Raw record").

use std::collections::HashMap;

use serde_json::{Map, Value};
use sqlx::Row;
use sqlx::any::AnyRow;

use crate::Result;
use crate::db::Db;

/// A table's rows.
#[derive(Debug, Default)]
pub struct Table {
    cols: Vec<String>,
    index: HashMap<String, usize>,
    rows: Vec<Vec<Value>>,
}

impl Table {
    /// Every row of `table`, in `order` (an ORDER BY list).
    pub async fn load(db: &Db, table: &str, order: &str) -> Result<Self> {
        let rows = db
            .rows(&format!("SELECT * FROM {table} ORDER BY {order}"), &[])
            .await?;
        let mut t = Table::default();
        if let Some(first) = rows.first() {
            use sqlx::Column;
            t.cols = first
                .columns()
                .iter()
                .map(|c| c.name().to_string())
                .collect();
            t.index = t
                .cols
                .iter()
                .enumerate()
                .map(|(i, c)| (c.clone(), i))
                .collect();
        }
        t.rows = rows.iter().map(|r| decode(r, t.cols.len())).collect();
        Ok(t)
    }

    /// The number of rows.
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Whether there are none.
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Row `i`.
    pub fn row(&self, i: usize) -> R<'_> {
        R {
            t: self,
            v: &self.rows[i],
        }
    }

    /// Every row.
    pub fn iter(&self) -> impl Iterator<Item = R<'_>> {
        self.rows.iter().map(|v| R { t: self, v })
    }

    /// The row of each value of integer column `col` (the last, if there are several).
    pub fn by(&self, col: &str) -> HashMap<i64, usize> {
        (0..self.len()).map(|i| (self.row(i).i(col), i)).collect()
    }

    /// The rows of each value of integer column `col`, in table order.
    pub fn group(&self, col: &str) -> HashMap<i64, Vec<usize>> {
        let mut out: HashMap<i64, Vec<usize>> = HashMap::new();
        for i in 0..self.len() {
            out.entry(self.row(i).i(col)).or_default().push(i);
        }
        out
    }
}

/// One row.
#[derive(Debug, Clone, Copy)]
pub struct R<'a> {
    t: &'a Table,
    v: &'a [Value],
}

impl<'a> R<'a> {
    fn get(&self, col: &str) -> Option<&'a Value> {
        self.t.index.get(col).map(|&i| &self.v[i])
    }

    /// An integer column (a boolean as 0 or 1); 0 when it's missing or NULL.
    pub fn i(&self, col: &str) -> i64 {
        match self.get(col) {
            Some(Value::Number(n)) => n.as_i64().unwrap_or(0),
            Some(Value::Bool(b)) => i64::from(*b),
            _ => 0,
        }
    }

    /// A text column; "" when it's missing or NULL.
    pub fn s(&self, col: &str) -> &'a str {
        match self.get(col) {
            Some(Value::String(s)) => s,
            _ => "",
        }
    }

    /// The row as an object, column by column.
    pub fn raw(&self) -> Value {
        let mut m = Map::new();
        for (c, v) in self.t.cols.iter().zip(self.v) {
            m.insert(c.clone(), v.clone());
        }
        Value::Object(m)
    }
}

/// A row's columns as JSON. The Any driver checks types on decode, so each column is tried as
/// an integer, then text, then a boolean, then a float.
fn decode(r: &AnyRow, n: usize) -> Vec<Value> {
    (0..n)
        .map(|i| {
            if let Ok(v) = r.try_get::<Option<i64>, _>(i) {
                return v.map_or(Value::Null, Value::from);
            }
            if let Ok(v) = r.try_get::<Option<String>, _>(i) {
                return v.map_or(Value::Null, Value::from);
            }
            if let Ok(v) = r.try_get::<Option<bool>, _>(i) {
                return v.map_or(Value::Null, Value::from);
            }
            if let Ok(v) = r.try_get::<Option<f64>, _>(i) {
                return v.map_or(Value::Null, Value::from);
            }
            Value::Null
        })
        .collect()
}
