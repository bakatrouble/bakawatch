//! Action-log snapshot: the entry shape the room snapshot carries, and the
//! projections that turn the stored log into it.

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value, json};
use time::OffsetDateTime;

use super::state::{ActionLogEntry, RoomState};

/// `room:snapshot` view of one log entry (the `actionLog` field).
///
/// Wire names are camelCase via `serde(rename_all)`: `at`, `roomId`,
/// `actorUserId`, `actorUsername?`, `action`, `payload` (always an object),
/// `error?`. `at` is the RFC 3339 instant the entry was recorded.
/// @openapi
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionLogSnapshotEntry {
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    pub room_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor_user_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor_username: Option<String>,
    pub action: String,
    #[serde(default = "empty_object")]
    pub payload: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

fn empty_object() -> Value {
    Value::Object(Map::new())
}

/// `Some(string)` for JSON strings, `None` for everything else (including
/// `null`/missing) — never an error, so a non-string `"error"` degrades
/// to no error instead of failing the envelope.
fn deserialize_optional_string_lenient<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: Deserializer<'de>,
{
    let raw = Option::<Value>::deserialize(deserializer)?;
    Ok(raw.and_then(|v| v.as_str().map(str::to_owned)))
}

/// Project one persisted entry into its snapshot view.
///
/// - `payload` is the entry's `detail` when it is a JSON object, otherwise
///   `{}` (an absent detail) or `{"value": detail}` (a non-object detail).
/// - `error` is lifted out of an object detail's string `"error"` field.
/// - `actor_username` resolves through the room's participants when the
///   actor still has a username set.
#[must_use]
pub fn snapshot_entry(state: &RoomState, entry: &ActionLogEntry) -> ActionLogSnapshotEntry {
    let actor_username = entry
        .actor_id
        .as_deref()
        .and_then(|id| state.participants.get(id).and_then(|p| p.username.clone()));
    let (payload, error) = match &entry.detail {
        None => (empty_object(), None),
        Some(Value::Object(map)) => {
            let value = Value::Object(map.clone());
            // Typed read of the string `"error"` field; a non-string or
            // otherwise unparsable detail degrades to no error.
            let error = serde_json::from_value::<DetailError>(value.clone())
                .ok()
                .and_then(|typed| typed.error);
            (value, error)
        }
        Some(other) => (json!({ "value": other }), None),
    };
    ActionLogSnapshotEntry {
        at: entry.at,
        room_id: state.room_id.clone(),
        actor_user_id: entry.actor_id.clone(),
        actor_username,
        action: entry.action.clone(),
        payload,
        error,
    }
}

/// Persisted entries, newest first (reverse of append order).
#[must_use]
pub fn persisted_newest_first(state: &RoomState) -> Vec<&ActionLogEntry> {
    state.action_log.iter().rev().collect()
}

/// Snapshot `actionLog` for `room:snapshot`: newest entry first.
#[must_use]
pub fn action_log_newest_first(state: &RoomState) -> Vec<ActionLogSnapshotEntry> {
    persisted_newest_first(state)
        .into_iter()
        .map(|entry| snapshot_entry(state, entry))
        .collect()
}

/// Typed view of an object detail for the snapshot `error` field: only a
/// string `"error"` lifts out. Any other JSON type (number, object, null)
/// decodes to `None`, matching the previous `as_str` read.
#[derive(Debug, Deserialize)]
struct DetailError {
    #[serde(default, deserialize_with = "deserialize_optional_string_lenient")]
    error: Option<String>,
}
