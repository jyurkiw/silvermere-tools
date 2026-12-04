//! `smt characters`: the characters of the world.

use crate::cli::CharactersArgs;
use crate::db::{Db, int, text};
use crate::{Result, table};

/// "First Last", or the first name alone.
pub fn full_name(first: &str, last: &str) -> String {
    format!("{first} {last}").trim().to_string()
}

/// `smt characters`: ID and full name.
pub async fn list(db: &Db, _args: &CharactersArgs) -> Result<String> {
    let rows = db
        .rows(
            "SELECT id, firstname, lastname FROM characters ORDER BY id",
            &[],
        )
        .await?;
    let mut out = Vec::new();
    for r in &rows {
        out.push(vec![
            int(r, "id")?.to_string(),
            full_name(&text(r, "firstname")?, &text(r, "lastname")?),
        ]);
    }
    Ok(table::render(&["ID", "Name"], out))
}
