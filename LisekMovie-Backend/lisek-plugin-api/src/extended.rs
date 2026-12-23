//! Faza 50: data an extension can deliver beyond what LisekMovie shows
//! today, kept for later (`item_external_metadata`).
//!
//! What arrives in a request made anyway travels inside the match, under
//! the key [`KEY`] of its fields ([`attach`]); the server takes it out
//! ([`take`]) before the match is stored, so nothing else ever sees it.
//! What needs a request of its own is asked for separately
//! ([`crate::MetadataProvider::extended`]), only when the administrator
//! switched that category on.

use serde_json::{Map, Value};

/// The key inside `ProviderMatch::fields`.
pub const KEY: &str = "_extended";

/// What a request of its own costs the provider's limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cost {
    /// Comes in a request made anyway.
    Free,
    /// Needs another request per title.
    Request,
}

/// One kind of extra data an extension can deliver.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Capability {
    /// `videos`, `relations`, `characters` …: `item_external_metadata.kind`.
    pub kind: &'static str,
    pub cost: Cost,
}

pub const fn free(kind: &'static str) -> Capability {
    Capability {
        kind,
        cost: Cost::Free,
    }
}

pub const fn request(kind: &'static str) -> Capability {
    Capability {
        kind,
        cost: Cost::Request,
    }
}

fn is_blank(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(s) => s.trim().is_empty(),
        Value::Array(a) => a.is_empty(),
        Value::Object(o) => o.is_empty(),
        _ => false,
    }
}

/// Drops empty values from an object, so a payload lists what is there.
pub fn compact(value: Value) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.into_iter()
                .map(|(k, v)| (k, compact(v)))
                .filter(|(_, v)| !is_blank(v))
                .collect(),
        ),
        Value::Array(items) => Value::Array(
            items
                .into_iter()
                .map(compact)
                .filter(|v| !is_blank(v))
                .collect(),
        ),
        other => other,
    }
}

/// Puts `payload` of `kind` into a match's fields; empty ones are left out.
pub fn attach(fields: &mut Value, kind: &str, payload: Value) {
    let payload = compact(payload);
    if is_blank(&payload) {
        return;
    }
    if let Some(map) = fields.as_object_mut() {
        let entry = map.entry(KEY).or_insert_with(|| Value::Object(Map::new()));
        if let Some(entry) = entry.as_object_mut() {
            entry.insert(kind.to_owned(), payload);
        }
    }
}

/// Takes every payload out of a match's fields: `(kind, payload)`.
pub fn take(fields: &mut Value) -> Vec<(String, Value)> {
    match fields.as_object_mut().and_then(|map| map.remove(KEY)) {
        Some(Value::Object(kinds)) => kinds.into_iter().collect(),
        _ => Vec::new(),
    }
}
