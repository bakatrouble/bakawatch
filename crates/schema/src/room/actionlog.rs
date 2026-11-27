//! Action-log snapshot: the entry shape the room snapshot carries, and the
//! projections that turn the stored log into it.

use serde::{Deserialize, Deserializer, Serialize};
use time::OffsetDateTime;

use super::action_detail::StoredActionLogDetail;
use super::state::{ActionLogEntry, RoomState};

/// `room:snapshot` view of one log entry (the `actionLog` field).
///
/// Wire names are camelCase via `serde(rename_all)`: `at`, `roomId`,
/// `actorUserId`, `actorUsername?`, `action`, `payload?`. `at` is the RFC 3339
/// instant the entry was recorded; `payload` is the entry's typed detail,
/// omitted when the entry has none.
/// @openapi
#[derive(Clone, Debug, PartialEq, Serialize)]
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
    /// The entry's detail, already typed per action (or kept verbatim for a
    /// code this version does not model).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payload: Option<StoredActionLogDetail>,
}

impl<'de> Deserialize<'de> for ActionLogSnapshotEntry {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Raw {
            #[serde(with = "time::serde::rfc3339")]
            at: OffsetDateTime,
            room_id: String,
            #[serde(default)]
            actor_user_id: Option<String>,
            #[serde(default)]
            actor_username: Option<String>,
            action: String,
            #[serde(default)]
            payload: Option<serde_json::Value>,
        }

        let raw = Raw::deserialize(deserializer)?;
        Ok(Self {
            at: raw.at,
            room_id: raw.room_id,
            actor_user_id: raw.actor_user_id,
            actor_username: raw.actor_username,
            action: raw.action.clone(),
            payload: raw
                .payload
                .map(|payload| StoredActionLogDetail::decode(&raw.action, payload)),
        })
    }
}

impl ActionLogSnapshotEntry {
    /// Project one persisted entry into its snapshot view.
    ///
    /// The payload is the entry's typed detail; `actor_username` resolves
    /// through the room's participants when the actor still has a username set.
    #[must_use]
    pub fn of(state: &RoomState, entry: &ActionLogEntry) -> Self {
        let actor_username = entry
            .actor_id
            .as_deref()
            .and_then(|id| state.participants.get(id).and_then(|p| p.username.clone()));
        Self {
            at: entry.at,
            room_id: state.room_id.clone(),
            actor_user_id: entry.actor_id.clone(),
            actor_username,
            action: entry.action.clone(),
            payload: entry.detail.clone(),
        }
    }
}

impl<'a> From<&'a RoomState> for Vec<&'a ActionLogEntry> {
    /// Persisted entries, newest first (reverse of append order).
    fn from(state: &'a RoomState) -> Self {
        state.action_log.iter().rev().collect()
    }
}

impl From<&RoomState> for Vec<ActionLogSnapshotEntry> {
    /// Snapshot `actionLog` for `room:snapshot`: newest entry first.
    fn from(state: &RoomState) -> Self {
        Vec::<&ActionLogEntry>::from(state)
            .into_iter()
            .map(|entry| ActionLogSnapshotEntry::of(state, entry))
            .collect()
    }
}
