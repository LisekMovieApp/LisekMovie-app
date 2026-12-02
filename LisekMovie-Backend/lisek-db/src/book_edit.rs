//! Faza 33: editing audiobooks and e-books by hand (migration 0039), the
//! same rules as for films and series:
//!
//! * a field changed by hand is locked — later scans keep it;
//! * "Przywróć z pliku" brings back what the last scan read from the files
//!   (kept in `scanned`) and unlocks the field;
//! * a cover chosen by hand (`cover_custom`) wins over the automatic one
//!   while it is there; removing it brings the automatic one back.

use serde_json::{Map, Value};
use uuid::Uuid;

use crate::{DbError, PgPool};

/// The two tables these rules apply to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BookTable {
    Audiobooks,
    Ebooks,
}

impl BookTable {
    fn name(self) -> &'static str {
        match self {
            Self::Audiobooks => "audiobooks",
            Self::Ebooks => "ebooks",
        }
    }

    /// The fields an administrator edits (all of them columns).
    pub fn fields(self) -> &'static [&'static str] {
        match self {
            Self::Audiobooks => &crate::audiobooks::EDITABLE,
            Self::Ebooks => &crate::ebooks::EDITABLE,
        }
    }
}

/// What an edit left behind: every editable field and which are locked.
#[derive(Debug, Clone, PartialEq)]
pub struct EditOutcome {
    pub values: Map<String, Value>,
    pub locked_fields: Vec<String>,
}

/// Pure part of an edit: which fields end up locked and with what value.
/// `wanted` holds the form's values (all editable fields); `restore` the
/// fields to bring back from the file (unlocked); a field whose value
/// changed is locked, one that did not keeps its lock state.
pub fn plan_edit(fields: &[&str], current: &Map<String, Value>, locked: &[String], scanned: &Map<String, Value>, wanted: &Map<String, Value>, restore: &[String]) -> EditOutcome {
    let mut values = Map::new();
    let mut locked_out: Vec<String> = Vec::new();
    for field in fields {
        let now = current.get(*field).cloned().unwrap_or(Value::Null);
        if restore.iter().any(|r| r == field) {
            values.insert(field.to_string(), scanned.get(*field).cloned().unwrap_or(now));
            continue;
        }
        let new = wanted.get(*field).cloned().unwrap_or_else(|| now.clone());
        if !same(&new, &now) || locked.iter().any(|l| l == field) {
            locked_out.push(field.to_string());
        }
        values.insert(field.to_string(), new);
    }
    EditOutcome { values, locked_fields: locked_out }
}

/// Equal values, with `2` and `2.0` the same number.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        _ => a == b,
    }
}

/// Applies an edit (see [`plan_edit`]). `None` when the book is gone.
pub async fn apply(pool: &PgPool, table: BookTable, book_id: Uuid, wanted: &Map<String, Value>, restore: &[String]) -> Result<Option<EditOutcome>, DbError> {
    let fields = table.fields();
    let name = table.name();
    let mut tx = pool.begin().await?;
    let row: Option<(Value, Vec<String>, Value)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT to_jsonb(t), t.locked_fields, t.scanned FROM {name} t WHERE t.id = $1 FOR UPDATE"
    )))
    .bind(book_id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((current, locked, scanned)) = row else {
        return Ok(None);
    };
    let empty = Map::new();
    let outcome = plan_edit(fields, current.as_object().unwrap_or(&empty), &locked, scanned.as_object().unwrap_or(&empty), wanted, restore);
    // jsonb_populate_record casts every value to its column's type.
    let columns = fields.join(", ");
    let sql = format!(
        "UPDATE {name} SET ({columns}) = (SELECT {columns} FROM jsonb_populate_record(NULL::{name}, $2)), locked_fields = $3, updated_at = now() WHERE id = $1"
    );
    sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(book_id)
        .bind(Value::Object(outcome.values.clone()))
        .bind(&outcome.locked_fields)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Some(outcome))
}

/// Stores a cover chosen by hand (already checked and scaled).
pub async fn set_custom_cover(pool: &PgPool, table: BookTable, book_id: Uuid, bytes: &[u8], content_type: &str) -> Result<bool, DbError> {
    let sql = format!("UPDATE {} SET cover_custom = $2, cover_custom_type = $3, updated_at = now() WHERE id = $1", table.name());
    Ok(sqlx::query(sqlx::AssertSqlSafe(sql)).bind(book_id).bind(bytes).bind(content_type).execute(pool).await?.rows_affected() > 0)
}

/// Back to the automatic cover.
pub async fn clear_custom_cover(pool: &PgPool, table: BookTable, book_id: Uuid) -> Result<bool, DbError> {
    let sql = format!("UPDATE {} SET cover_custom = NULL, cover_custom_type = NULL, updated_at = now() WHERE id = $1", table.name());
    Ok(sqlx::query(sqlx::AssertSqlSafe(sql)).bind(book_id).execute(pool).await?.rows_affected() > 0)
}

/// The cover chosen by hand, if any: bytes and MIME type.
pub async fn custom_cover(pool: &PgPool, table: BookTable, book_id: Uuid) -> Result<Option<(Vec<u8>, String)>, DbError> {
    let sql = format!("SELECT cover_custom, cover_custom_type FROM {} WHERE id = $1 AND cover_custom IS NOT NULL", table.name());
    let row: Option<(Vec<u8>, Option<String>)> = sqlx::query_as(sqlx::AssertSqlSafe(sql)).bind(book_id).fetch_optional(pool).await?;
    Ok(row.map(|(b, t)| (b, t.unwrap_or_else(|| "image/jpeg".into()))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn map(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    const FIELDS: [&str; 3] = ["title", "author", "year"];

    #[test]
    fn only_changed_fields_are_locked() {
        let current = map(json!({"title": "Lalka", "author": "Prus", "year": 1890}));
        let out = plan_edit(&FIELDS, &current, &[], &Map::new(), &map(json!({"title": "Lalka (wyd. 2)", "author": "Prus", "year": 1890.0})), &[]);
        assert_eq!(out.locked_fields, ["title"]);
        assert_eq!(out.values["title"], "Lalka (wyd. 2)");
    }

    #[test]
    fn a_lock_stays_until_the_field_is_restored() {
        let current = map(json!({"title": "Moja Lalka", "author": "Prus", "year": 1890}));
        let scanned = map(json!({"title": "Lalka", "author": "Bolesław Prus", "year": 1890}));
        let locked = vec!["title".to_string()];
        let kept = plan_edit(&FIELDS, &current, &locked, &scanned, &current, &[]);
        assert_eq!(kept.locked_fields, ["title"]);
        let restored = plan_edit(&FIELDS, &current, &locked, &scanned, &current, &["title".into()]);
        assert!(restored.locked_fields.is_empty());
        assert_eq!(restored.values["title"], "Lalka");
        // A field the scan never saw keeps its value when restored.
        let unknown = plan_edit(&FIELDS, &current, &locked, &Map::new(), &current, &["title".into()]);
        assert_eq!(unknown.values["title"], "Moja Lalka");
    }

    #[test]
    fn a_missing_form_field_keeps_the_stored_value() {
        let current = map(json!({"title": "Lalka", "author": "Prus", "year": null}));
        let out = plan_edit(&FIELDS, &current, &[], &Map::new(), &map(json!({"title": "Lalka"})), &[]);
        assert_eq!(out.values["author"], "Prus");
        assert!(out.locked_fields.is_empty());
    }
}
