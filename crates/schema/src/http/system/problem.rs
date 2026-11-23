//! Typed mirrors of the RFC 9457 problem bodies the server really sends.
//!
//! The builders in `bakawatch_api::routes::http_problem` emit exactly this shape
//! (`Content-Type: application/problem+json`):
//!
//! - `type`: `bakawatch:problem:<code>` (the stable code)
//! - `title`: the status reason phrase
//! - `status`: the numeric status
//! - `detail`: the handler message, omitted when absent
//! - `error`: the same stable code
//! - `rooms`: only on the owned-rooms `400` of `DELETE /api/account`
//!
//! One [`ProblemBody`] covers every error response: `rooms` is present only
//! on the owned-rooms refusal, absent elsewhere. oas-forge `@problem` emits
//! a fixed `ProblemDetails` schema without `error` (and `rooms`), which
//! would under-document the contract the web relies on (it matches the full
//! `type` value and shows `title`/`status`), so error responses use
//! `@return STATUS: $ProblemBody application/problem+json` instead.

use serde::{Deserialize, Serialize};

/// Every error response body. `detail` and `rooms` are omitted when absent;
/// `rooms` carries the owned room ids only on the owned-rooms `400` of
/// `DELETE /api/account` (sorted, always present there).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
/// @openapi
pub struct ProblemBody {
    /// The `bakawatch:problem:<code>` URN.
    #[serde(rename = "type")]
    pub ty: String,
    /// The status reason phrase.
    pub title: String,
    /// The numeric status.
    pub status: u16,
    /// The handler message, omitted when the handler has none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// The stable code, same as the URN suffix.
    pub error: String,
    /// Owned room ids; present only on the owned-rooms `400`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rooms: Option<Vec<String>>,
}

/// Backwards-compatible alias: the owned-rooms refusal is a [`ProblemBody`]
/// with `rooms` always present.
pub type OwnedRoomsProblem = ProblemBody;
