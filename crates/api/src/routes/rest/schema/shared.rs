//! Shared anonymous identity pair for REST mutation bodies.
//!
//! Logged-in callers authenticate with the session cookie and omit the
//! pair; anonymous callers attach the browser-kept `userId + userSecret`
//! pair. The pair nests as a typed `identity` field so the shape is declared
//! once instead of repeated on every DTO.

use serde::{Deserialize, Serialize};

/// Anonymous caller identity: the browser-kept pair, verified against the
/// stored hash when no session is present. Both members are optional so an
/// absent `identity` object and `{}` behave the same (no identity).
/// @openapi
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnonymousIdentity {
    /// Anonymous caller id (ignored when a session is present).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_id: Option<String>,
    /// Anonymous caller secret (ignored when a session is present).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_secret: Option<String>,
}

impl AnonymousIdentity {
    /// Borrowed id, when present.
    #[must_use]
    pub fn id(&self) -> Option<&str> {
        self.user_id.as_deref()
    }

    /// Borrowed secret, when present.
    #[must_use]
    pub fn secret(&self) -> Option<&str> {
        self.user_secret.as_deref()
    }
}
