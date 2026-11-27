//! Action-log snapshot: the entry shape the room snapshot carries, and the
//! projections that turn the stored log into it.

use serde::{Deserialize, Deserializer, Serialize};
use time::OffsetDateTime;

use super::action_detail::ActionLogDetail;
use super::state::RoomState;

/// Read a room's action log, dropping every entry whose detail does not
/// match its action code: a code this version does not record, or a detail
/// whose shape changed. Each drop is logged at warn.
pub fn deserialize_action_log<'de, D>(deserializer: D) -> Result<Vec<ActionLogEntry>, D::Error>
where
    D: Deserializer<'de>,
{
    let raw = Vec::<serde_json::Value>::deserialize(deserializer)?;
    Ok(raw
        .into_iter()
        .filter_map(|value| match ActionLogEntry::deserialize(value) {
            Ok(entry) => Some(entry),
            Err(err) => {
                tracing::warn!(error = %err, "dropped an action-log entry that does not match its shape");
                None
            }
        })
        .collect())
}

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
    pub payload: Option<ActionLogDetail>,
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

impl From<&RoomState> for Vec<ActionLogSnapshotEntry> {
    /// Snapshot `actionLog` for `room:snapshot`: newest entry first.
    fn from(state: &RoomState) -> Self {
        state
            .persisted_action_log()
            .into_iter()
            .map(|entry| ActionLogSnapshotEntry::of(state, entry))
            .collect()
    }
}

/// One action-log entry (no chat; filters only).
/// @openapi
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionLogEntry {
    pub action: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor_id: Option<String>,
    /// When the entry was recorded.
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<ActionLogDetail>,
}

impl ActionLogEntry {
    /// An entry without a detail (a code this version does not model).
    #[must_use]
    pub fn new(action: &str, actor_id: Option<&str>, at: OffsetDateTime) -> Self {
        Self {
            action: action.to_owned(),
            actor_id: actor_id.map(str::to_owned),
            at,
            detail: None,
        }
    }

    /// An entry for one recorded action: the action code comes from the
    /// detail, so the two can never disagree.
    #[must_use]
    pub fn with_detail(
        detail: ActionLogDetail,
        actor_id: Option<&str>,
        at: OffsetDateTime,
    ) -> Self {
        Self {
            action: detail.action().to_owned(),
            actor_id: actor_id.map(str::to_owned),
            at,
            detail: Some(detail),
        }
    }
}

impl<'de> Deserialize<'de> for ActionLogEntry {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Raw {
            action: String,
            #[serde(default)]
            actor_id: Option<String>,
            #[serde(with = "time::serde::rfc3339")]
            at: OffsetDateTime,
            #[serde(default)]
            detail: Option<serde_json::Value>,
        }

        let raw = Raw::deserialize(deserializer)?;
        let detail = match raw.detail {
            None => None,
            Some(value) => Some(ActionLogDetail::decode(&raw.action, value).ok_or_else(|| {
                serde::de::Error::custom(format!("detail does not match action {}", raw.action))
            })?),
        };
        Ok(Self {
            action: raw.action,
            actor_id: raw.actor_id,
            at: raw.at,
            detail,
        })
    }
}
