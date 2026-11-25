use axum::Json;
use axum::http::StatusCode;
use serde_json::Value;

use bakawatch_api::routes::playlist::*;
use bakawatch_realtime::playlist::cmd::PlaylistCmdError;
use bakawatch_realtime::playlist::rest::PlaylistRestError;
use bakawatch_realtime::playlist::rest::auth::AuthDeny;
use bakawatch_schema::http::{AddUrlRequest, ImportRequest, MoveRequest, RenameRequest};

#[test]
fn reducer_errors_map_to_ws_nack_codes() {
    use axum::body::to_bytes;

    fn code(error: &PlaylistCmdError) -> (u16, &'static str) {
        let response = error_response(PlaylistRestError::from(error));
        let status = response.status().as_u16();
        let body = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("runtime")
            .block_on(to_bytes(response.into_body(), 64 * 1024))
            .expect("body reads");
        let value: Value = serde_json::from_slice(&body).expect("json");
        let code = match error {
            PlaylistCmdError::Limit => "playlist_limit",
            PlaylistCmdError::Ssrf(_) => "ssrf_blocked",
            PlaylistCmdError::NotFound => "item_not_found",
            PlaylistCmdError::OutOfRange | PlaylistCmdError::BadPayload => "invalid_payload",
            PlaylistCmdError::Unauthorized | PlaylistCmdError::SelectLocked => "unauthorized",
        };
        assert_eq!(value["error"], code);
        assert_eq!(value["type"], format!("bakawatch:problem:{code}"));
        (status, code)
    }

    assert_eq!(
        code(&PlaylistCmdError::Limit),
        (409, "playlist_limit"),
        "limit conflicts"
    );
    assert_eq!(
        code(&PlaylistCmdError::Ssrf("private".to_owned())),
        (400, "ssrf_blocked"),
        "ssrf rejects the URL"
    );
    assert_eq!(
        code(&PlaylistCmdError::NotFound),
        (404, "item_not_found"),
        "unknown item 404s"
    );
    assert_eq!(
        code(&PlaylistCmdError::OutOfRange),
        (400, "invalid_payload"),
        "out-of-range move is a bad payload"
    );
    assert_eq!(
        code(&PlaylistCmdError::BadPayload),
        (400, "invalid_payload"),
        "blank rename is a bad payload"
    );
    assert_eq!(
        code(&PlaylistCmdError::Unauthorized),
        (403, "unauthorized"),
        "role denials stay 403"
    );
}

#[test]
fn malformed_bodies_decode_to_invalid_payload() {
    fn is_invalid<T>(result: &Result<T, PlaylistRestError>) -> bool {
        matches!(result, Err(PlaylistRestError::InvalidPayload))
    }

    assert!(is_invalid::<AddUrlRequest>(&decode_body(Some(Json(
        serde_json::json!({"url": 42})
    )))));
    assert!(is_invalid::<RenameRequest>(&decode_body(None)));
    assert!(
        is_invalid::<MoveRequest>(&decode_body(Some(Json(serde_json::json!({"toIndex": -1}))))),
        "negative index is not a u64"
    );
    assert!(
        is_invalid::<ImportRequest>(&decode_body(Some(Json(
            serde_json::json!({"previewId": "p"})
        )))),
        "entryIds is required"
    );
}

#[test]
fn denials_render_403_unauthorized_problems() {
    use axum::body::to_bytes;

    let response = error_response(PlaylistRestError::from(AuthDeny::Unauthorized("nope")));
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert_eq!(
        response.headers()["content-type"],
        bakawatch_api::routes::http_problem::PROBLEM_CONTENT_TYPE
    );
    let body = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("runtime")
        .block_on(to_bytes(response.into_body(), 64 * 1024))
        .expect("body reads");
    let value: Value = serde_json::from_slice(&body).expect("json");
    assert_eq!(value["error"], "unauthorized");
    assert_eq!(value["type"], "bakawatch:problem:unauthorized");
    assert_eq!(value["status"], 403);
}
