//! Rooms schemas.

pub mod mine;
pub mod playlist;
pub mod settings;

use serde::Deserialize;

use crate::http::AnonymousIdentity;
use crate::room::Role;

// Room endpoint DTOs (`DELETE /api/rooms/{id}`, `PUT
// /api/rooms/{id}/participants/{userId}/role`).

/// `PUT /api/rooms/{id}/participants/{userId}/role` JSON body: the new
/// role for one participant (`moderator` or `guest`; `owner` is rejected
/// as `invalid_payload`). Anonymous owners pass their browser-kept identity;
/// logged-in callers only send the role.
/// @openapi
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParticipantRoleRequest {
    /// New role for the target participant.
    pub role: Role,
    /// Anonymous owner identity (ignored when a session is present).
    #[serde(default)]
    pub identity: AnonymousIdentity,
}
/// `DELETE /api/rooms/{id}` JSON body. Anonymous owners pass their
/// browser-kept identity; logged-in callers only need `confirm`.
/// @openapi
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteRequest {
    /// Must equal the room slug exactly.
    pub confirm: String,
    /// Anonymous owner identity (ignored when a session is present).
    #[serde(default)]
    pub identity: AnonymousIdentity,
}
