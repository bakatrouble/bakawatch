//! Room endpoint DTOs (`DELETE /api/rooms/{id}`, `PUT
//! /api/rooms/{id}/participants/{userId}/role`).

use serde::Deserialize;

use crate::realtime::state::Role;

/// `PUT /api/rooms/{id}/participants/{userId}/role` JSON body: the new
/// role for one participant (`moderator` or `guest`; `owner` is rejected
/// as `invalid_payload`). Anonymous owners pass their browser-kept pair;
/// logged-in callers only send the role.
/// @openapi
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParticipantRoleRequest {
    /// New role for the target participant.
    pub role: Role,
    /// Anonymous owner id (ignored when a session is present).
    #[serde(default)]
    pub user_id: Option<String>,
    /// Anonymous owner secret (ignored when a session is present).
    #[serde(default)]
    pub user_secret: Option<String>,
}
/// `DELETE /api/rooms/{id}` JSON body. Anonymous owners pass their
/// browser-kept pair; logged-in callers only need `confirm`.
/// @openapi
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteRequest {
    /// Must equal the room slug exactly.
    pub confirm: String,
    /// Anonymous owner id (ignored when a session is present).
    #[serde(default)]
    pub user_id: Option<String>,
    /// Anonymous owner secret (ignored when a session is present).
    #[serde(default)]
    pub user_secret: Option<String>,
}
