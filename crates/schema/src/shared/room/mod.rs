//! Room schemas.

pub mod join;
pub mod lifecycle;
pub mod presence;
pub mod security;
pub mod snapshot;

use serde::{Deserialize, Serialize};

/// `room:error` payload: the error code plus the optional detail the
/// failing path carries — `reason` for resolver/preview failures,
/// `retryAfterMs` for `rate_limited` only. Matches
/// [`crate::realtime::dispatch::router::error_event`] and the preview
/// failure events.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
pub struct RoomErrorPayload {
    /// Error code (`invalid_payload`, `rate_limited`, ...).
    pub code: String,
    /// Failure reason for resolver/preview failures.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Retry delay (ms); rides along on `rate_limited` only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_after_ms: Option<u64>,
}

/// Server-to-client room error.
///
/// Codes include `invalid_payload`, `unauthorized`, `rate_limited`,
/// `room_not_found`, `internal`, `target_not_in_room`, `preview_not_found`,
/// `confirm_mismatch`, `create_forbidden`, `slug_taken`, `slug_invalid`,
/// `playlist_limit`, `ssrf_blocked`, `resolve_failed`,
/// `cannot_change_owner`, and `item_not_found`. `retryAfterMs` rides along on
/// `rate_limited` only; `reason` carries the resolver/preview detail.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "room:error"
pub struct RoomErrorMessage {
    /// Message name, fixed to `room:error`.
    #[serde(rename = "type")]
    pub msg_type: String,
    /// `{code, reason?, retryAfterMs?}`.
    pub payload: RoomErrorPayload,
}

impl RoomErrorMessage {
    /// Wire name of this message.
    pub const TYPE: &'static str = "room:error";

    /// Build the error for `code`; `retry_after_ms` rides along on
    /// `rate_limited` only.
    #[must_use]
    pub fn new(code: &str, retry_after_ms: Option<u64>) -> Self {
        Self {
            msg_type: Self::TYPE.to_owned(),
            payload: RoomErrorPayload {
                code: code.to_owned(),
                reason: None,
                retry_after_ms,
            },
        }
    }

    /// Build the error for `code` with a failure `reason` (resolver/preview
    /// failures).
    #[must_use]
    pub fn with_reason(code: &str, reason: &str) -> Self {
        Self {
            msg_type: Self::TYPE.to_owned(),
            payload: RoomErrorPayload {
                code: code.to_owned(),
                reason: Some(reason.to_owned()),
                retry_after_ms: None,
            },
        }
    }
}
