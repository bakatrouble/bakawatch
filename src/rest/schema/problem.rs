//! Typed mirrors of the RFC 9457 problem bodies the server really sends.
//!
//! The builders in [`crate::http_problem`] emit exactly this shape
//! (`Content-Type: application/problem+json`):
//!
//! - `type`: `bakasync:problem:<code>` (the stable code)
//! - `title`: the status reason phrase
//! - `status`: the numeric status
//! - `detail`: the handler message, omitted when absent
//! - `error`: the same stable code (kept for existing clients)
//! - `rooms`: only on the owned-rooms `400` of `DELETE /api/account`
//!
//! These structs exist so the OpenAPI document (`crate::openapi`) can
//! reference the real wire shape. oas-forge `@problem` emits a fixed
//! `ProblemDetails` schema without `error` (and `rooms`), which would
//! under-document the contract the web relies on (it matches the full
//! `type` value and shows `title`/`status`), so error responses use
//! `@return STATUS: $ProblemBody application/problem+json` instead.

use serde::Serialize;

/// Every error response body, except the owned-rooms `400` (see
/// [`OwnedRoomsProblem`]). `detail` and `rooms` are omitted when absent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
/// @openapi
pub struct ProblemBody {
    /// The `bakasync:problem:<code>` URN.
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

/// The owned-rooms `400` of `DELETE /api/account`: the problem plus the
/// room ids the dialog names. `rooms` is always present here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
/// @openapi
pub struct OwnedRoomsProblem {
    /// The `bakasync:problem:owned_rooms` URN.
    #[serde(rename = "type")]
    pub ty: String,
    /// The status reason phrase (`Bad Request`).
    pub title: String,
    /// The numeric status (400).
    pub status: u16,
    /// The handler message, omitted when the handler has none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// The stable code (`owned_rooms`).
    pub error: String,
    /// Owned room ids, sorted; always present on this response.
    pub rooms: Vec<String>,
}

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;
    use serde_json::{Value, json};

    use super::*;
    use crate::http_problem::{problem_response, problem_response_with_members};

    async fn body_of(response: axum::response::Response) -> Value {
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("body reads");
        serde_json::from_slice(&bytes).expect("body is JSON")
    }

    #[tokio::test]
    async fn problem_body_matches_the_builder() {
        let served = body_of(problem_response(
            StatusCode::NOT_FOUND,
            "room_not_found",
            Some("no such room"),
        ))
        .await;
        let typed = serde_json::to_value(ProblemBody {
            ty: "bakasync:problem:room_not_found".to_owned(),
            title: "Not Found".to_owned(),
            status: 404,
            detail: Some("no such room".to_owned()),
            error: "room_not_found".to_owned(),
            rooms: None,
        })
        .expect("typed problem serializes");
        assert_eq!(served, typed);
        assert_eq!(
            served,
            json!({
                "type": "bakasync:problem:room_not_found",
                "title": "Not Found",
                "status": 404,
                "detail": "no such room",
                "error": "room_not_found",
            })
        );
    }

    #[tokio::test]
    async fn owned_rooms_problem_matches_the_builder() {
        let served = body_of(problem_response_with_members(
            StatusCode::BAD_REQUEST,
            "owned_rooms",
            Some("delete or transfer owned rooms first"),
            &[("rooms", json!(["b", "a"]))],
            Default::default(),
        ))
        .await;
        let typed = serde_json::to_value(OwnedRoomsProblem {
            ty: "bakasync:problem:owned_rooms".to_owned(),
            title: "Bad Request".to_owned(),
            status: 400,
            detail: Some("delete or transfer owned rooms first".to_owned()),
            error: "owned_rooms".to_owned(),
            rooms: ["b".to_owned(), "a".to_owned()].into(),
        })
        .expect("typed problem serializes");
        assert_eq!(served, typed);
        assert_eq!(served["rooms"], json!(["b", "a"]));
    }
}
