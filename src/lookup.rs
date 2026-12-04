//! Finding things by number or name, and search patterns.

use crate::characters::like_escape;
use crate::db::{Arg, Db, int};
use crate::{Error, Result};

/// A search pattern as a LIKE pattern, compared with `lower()` on both sides. Plain text
/// matches anywhere in the name; with `*` (any run) or `?` (one character) the pattern
/// must match the whole name.
pub fn like(pattern: &str) -> String {
    let p = like_escape(pattern);
    if pattern.contains(['*', '?']) {
        p.replace('*', "%").replace('?', "_")
    } else {
        format!("%{p}%")
    }
}

/// The record of `table` that `who` names: a number, or the name (case ignored), or
/// failing that the first (by number) whose name starts with it. `what` names it in the
/// error.
pub async fn find(db: &Db, table: &str, who: &str, what: &str) -> Result<i64> {
    let found = if let Ok(n) = who.parse::<i64>() {
        db.row(
            &format!("SELECT number FROM {table} WHERE number = $1"),
            &[Arg::Int(n)],
        )
        .await?
    } else {
        match db
            .row(
                &format!(
                    "SELECT number FROM {table} WHERE lower(name) = lower($1) ORDER BY number"
                ),
                &[who.into()],
            )
            .await?
        {
            Some(r) => Some(r),
            None => {
                db.row(
                    &format!(
                        "SELECT number FROM {table} WHERE lower(name) LIKE lower($1) \
                         ESCAPE '\\' ORDER BY number"
                    ),
                    &[format!("{}%", like_escape(who)).into()],
                )
                .await?
            }
        }
    };
    match found {
        Some(r) => int(&r, "number"),
        None => Err(Error::NotFound(format!("no {what} {who}"))),
    }
}

/// `names[code]`, or the code itself.
pub fn named(names: &[&str], code: i64) -> String {
    usize::try_from(code)
        .ok()
        .and_then(|i| names.get(i))
        .map_or_else(|| code.to_string(), |s| (*s).to_string())
}

#[cfg(test)]
mod tests {
    use super::like;

    #[test]
    fn plain_text_matches_anywhere_and_wildcards_the_whole_name() {
        assert_eq!(like("rat"), "%rat%");
        assert_eq!(like("*rat"), "%rat");
        assert_eq!(like("r?t"), "r_t");
        assert_eq!(like("50%"), "%50\\%%");
        assert_eq!(like("a_b*"), "a\\_b%");
    }
}
