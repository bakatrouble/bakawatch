//! Bad request bodies on the playlist REST routes, through the production
//! problem layer: each failure class answers the pinned status, problem code
//! and title. The bodies are axum's own `Json` (required) and `Option<Json>`
//! (remove and retry, where a session caller sends no body) extractors; their
//! rejections reach the client through the problem normalizer, so the codes
//! are the status-derived ones.

use axum::body::Body;
use axum::http::Request;
use serde_json::Value;
use tower::ServiceExt as _;
use tower_sessions::MemoryStore;

use bakawatch_api::routes::transport::problem::with_problem_layer;
use bakawatch_realtime::hub::RoomHub;
use bakawatch_store::test_helpers::live_store;

use super::helpers::*;

const JSON: Option<&str> = Some("application/json");

/// Send one request and return its status, `content-type`, and body (JSON
/// when it parses, else the text).
async fn send(
    app: axum::Router,
    method: &str,
    uri: &str,
    content_type: Option<&str>,
    body: Option<&str>,
) -> (u16, Option<String>, Value) {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(content_type) = content_type {
        builder = builder.header("content-type", content_type);
    }
    let body = body.map_or_else(Body::empty, |text| Body::from(text.to_owned()));
    let response = app.oneshot(builder.body(body).unwrap()).await.unwrap();
    let status = response.status().as_u16();
    let content = response
        .headers()
        .get("content-type")
        .map(|value| value.to_str().unwrap().to_owned());
    let bytes = axum::body::to_bytes(response.into_body(), 64 * 1024)
        .await
        .unwrap();
    let value = serde_json::from_slice(&bytes)
        .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into_owned()));
    (status, content, value)
}

/// Each case: the route family, method, path, request content type, request
/// body, then the pinned status, problem code, and problem title.
#[expect(clippy::type_complexity, reason = "one flat table row per case")]
fn cases() -> Vec<(
    &'static str,
    &'static str,
    &'static str,
    Option<&'static str>,
    Option<&'static str>,
    u16,
    &'static str,
    &'static str,
)> {
    const ADD: &str = "/api/rooms/room-1/playlist/items";
    const LOCAL: &str = "/api/rooms/room-1/playlist/items/local";
    const MOVE: &str = "/api/rooms/room-1/playlist/items/item-1/move";
    const REMOVE: &str = "/api/rooms/room-1/playlist/items/item-1";
    const IMPORT: &str = "/api/rooms/room-1/playlist/import";
    // A body that decodes as JSON but not into the DTO (`JsonDataError`).
    const SHAPE: (u16, &str, &str) = (422, "unprocessable_entity", "Unprocessable Entity");
    // A body that is not JSON (`JsonSyntaxError`, also an empty JSON body).
    const SYNTAX: (u16, &str, &str) = (400, "bad_request", "Bad Request");
    // No `Content-Type` on a required body (`MissingJsonContentType`) and a
    // wrong `Content-Type` both answer 415.
    const MISSING_TYPE: (u16, &str, &str) =
        (415, "unsupported_media_type", "Unsupported Media Type");
    const MEDIA: (u16, &str, &str) = (415, "unsupported_media_type", "Unsupported Media Type");
    // `Option<Json>`: no body and no `Content-Type` is accepted (a session
    // caller sends none), so the request reaches the room lookup; the room
    // here does not exist.
    const NO_BODY: (u16, &str, &str) = (404, "room_not_found", "Not Found");
    let rows: Vec<(
        &str,
        &str,
        &str,
        Option<&str>,
        Option<&str>,
        (u16, &str, &str),
    )> = vec![
        ("add url", "POST", ADD, None, None, MISSING_TYPE),
        ("add url", "POST", ADD, JSON, Some(r#"{"url":42}"#), SHAPE),
        ("add url", "POST", ADD, JSON, Some(r#"{"url":"#), SYNTAX),
        (
            "add url",
            "POST",
            ADD,
            Some("text/plain"),
            Some(r#"{"url":"https://example.com/a.mp4"}"#),
            MEDIA,
        ),
        (
            "add local",
            "POST",
            LOCAL,
            JSON,
            Some(r#"{"name":7}"#),
            SHAPE,
        ),
        ("move", "POST", MOVE, None, None, MISSING_TYPE),
        ("move", "POST", MOVE, JSON, Some(r#"{"toIndex":-1}"#), SHAPE),
        ("move", "POST", MOVE, JSON, Some("[1"), SYNTAX),
        (
            "remove",
            "DELETE",
            REMOVE,
            JSON,
            Some(r#"{"identity":5}"#),
            SHAPE,
        ),
        (
            "remove",
            "DELETE",
            REMOVE,
            Some("text/plain"),
            Some("{}"),
            MEDIA,
        ),
        ("remove", "DELETE", REMOVE, None, None, NO_BODY),
        ("import", "POST", IMPORT, None, None, MISSING_TYPE),
        (
            "import",
            "POST",
            IMPORT,
            JSON,
            Some(r#"{"previewId":"p"}"#),
            SHAPE,
        ),
        (
            "import",
            "POST",
            IMPORT,
            JSON,
            Some(r#"{"previewId":"p","entryIds":"e"}"#),
            SHAPE,
        ),
        ("import", "POST", IMPORT, JSON, Some("{"), SYNTAX),
    ];
    rows.into_iter()
        .map(|(family, method, path, ct, body, (status, code, title))| {
            (family, method, path, ct, body, status, code, title)
        })
        .collect()
}

#[tokio::test]
async fn bad_bodies_answer_the_pinned_problem_per_class() {
    let store = live_store().await;
    let sessions = MemoryStore::default();
    let hub = RoomHub::new(store.clone());
    for (family, method, path, content_type, body, status, code, title) in cases() {
        let served = with_problem_layer(app(store.clone(), &sessions, hub.clone()));
        let (got_status, got_type, got_body) = send(served, method, path, content_type, body).await;
        let case = format!("{family}: {method} {path} {content_type:?} {body:?}");
        assert_eq!(got_status, status, "{case}");
        assert_eq!(
            got_type.as_deref(),
            Some("application/problem+json"),
            "{case}"
        );
        assert_eq!(got_body["error"], code, "{case}");
        assert_eq!(got_body["status"], status, "{case}");
        assert_eq!(got_body["title"], title, "{case}");
        assert_eq!(
            got_body["type"],
            format!("bakawatch:problem:{code}"),
            "{case}"
        );
    }
}
