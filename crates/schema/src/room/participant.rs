//! Room participants: who created the room, who is in it, and the transient
//! state each connected participant carries.

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use super::presence::PresenceFields;
use super::state::{OwnerKind, Role};

/// Audit record of who created the room (stable across ownership transfers).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Creator {
    pub id: String,
    pub kind: OwnerKind,
}

/// Buffering wait: the room is held paused while a moderator or owner stalls.
/// Set only while `paused` is true; cleared on resume, play, or pause.
/// @openapi
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackWait {
    /// Server clock (ms) when the room started waiting.
    pub since_ms: i64,
    /// User ids the room is waiting for right now, sorted.
    pub viewers: Vec<String>,
    /// User ids whose stall hit the cap during this wait, sorted.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub capped: Vec<String>,
}

/// Notice that a wait ended with viewers still stalled past the cap.
/// @openapi
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StallNotice {
    /// User ids the room stopped waiting for.
    pub user_ids: Vec<String>,
    /// Server clock (ms) when the wait ended.
    pub at_ms: i64,
}

/// One entry in the room's `participants` map (keyed by user id).
/// @openapi
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Participant {
    pub role: Role,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    /// Join time; decides prune succession order.
    #[serde(with = "time::serde::rfc3339")]
    pub connected_at: OffsetDateTime,
    /// Presence write-back, flattened so snapshots keep the flat participant shape.
    #[serde(default, flatten)]
    pub presence: PresenceFields,
}

impl Participant {
    #[must_use]
    pub fn new(role: Role, connected_at: OffsetDateTime) -> Self {
        Self {
            role,
            username: None,
            connected_at,
            presence: PresenceFields::default(),
        }
    }

    /// The entry of a participant with no socket: it keeps its durable role,
    /// carries no presence, and is stamped with the Unix epoch.
    #[must_use]
    pub fn offline(role: Role) -> Self {
        Self::new(role, OffsetDateTime::UNIX_EPOCH)
    }

    /// `true` while the participant has a socket. An offline entry is stamped
    /// with [`OffsetDateTime::UNIX_EPOCH`] (see [`Participant::offline`]).
    #[must_use]
    pub fn is_connected(&self) -> bool {
        self.connected_at != OffsetDateTime::UNIX_EPOCH
    }
}
