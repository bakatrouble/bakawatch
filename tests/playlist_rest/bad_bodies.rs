//! Bad request bodies on the playlist REST routes, through the production
//! problem layer: each failure class answers the pinned status, problem code
//! and title. The routes cover every body family: add (URL and local), move,
//! remove (optional-body DTO), and import.

use axum::body::Body;
use axum::http::Request;
use serde_json::Value;
use tower::ServiceExt as _;
use tower_sessions::MemoryStore;

use bakawatch_api::routes::http_problem::with_problem_layer;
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
    const INVALID: (u16, &str, &str) = (400, "invalid_payload", "Bad Request");
    const SYNTAX: (u16, &str, &str) = (400, "bad_request", "Bad Request");
    const MEDIA: (u16, &str, &str) = (415, "unsupported_media_type", "Unsupported Media Type");
    let rows: Vec<(
        &str,
        &str,
        &str,
        Option<&str>,
        Option<&str>,
        (u16, &str, &str),
    )> = vec![
        ("add url", "POST", ADD, None, None, INVALID),
        ("add url", "POST", ADD, JSON, Some(r#"{"url":42}"#), INVALID),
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
            INVALID,
        ),
        ("move", "POST", MOVE, None, None, INVALID),
        (
            "move",
            "POST",
            MOVE,
            JSON,
            Some(r#"{"toIndex":-1}"#),
            INVALID,
        ),
        ("move", "POST", MOVE, JSON, Some("[1"), SYNTAX),
        (
            "remove",
            "DELETE",
            REMOVE,
            JSON,
            Some(r#"{"identity":5}"#),
            INVALID,
        ),
        (
            "remove",
            "DELETE",
            REMOVE,
            Some("text/plain"),
            Some("{}"),
            MEDIA,
        ),
        ("import", "POST", IMPORT, None, None, INVALID),
        (
            "import",
            "POST",
            IMPORT,
            JSON,
            Some(r#"{"previewId":"p"}"#),
            INVALID,
        ),
        (
            "import",
            "POST",
            IMPORT,
            JSON,
            Some(r#"{"previewId":"p","entryIds":"e"}"#),
            INVALID,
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
