//! `GET /api.json`: the utoipa OpenAPI document (S04, PLAN §3).
//!
//! The document parses as JSON, carries the crate title and version,
//! lists every path in PLAN §2.2, and registers the components for the
//! request and response types.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use tower::ServiceExt;

use bakasync::media::ytdlp::YtDlpMetrics;
use bakasync::routes::HealthState;

fn app() -> axum::Router {
    let state = HealthState::fake(
        false,
        false,
        YtDlpMetrics::default(),
        serde_json::Value::Null,
    );
    bakasync::routes::health::router(state).merge(bakasync::openapi::router())
}

async fn spec() -> serde_json::Value {
    let response = app()
        .oneshot(
            Request::builder()
                .uri("/api.json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
        .await
        .unwrap();
    serde_json::from_slice(&bytes).expect("/api.json must parse as JSON")
}

/// Every path in PLAN §2.2 served by the HTTP router.
const EXPECTED_PATHS: &[&str] = &[
    "/api/health",
    "/api/ready",
    "/api/media/check",
    "/api/media/proxy/{token}",
    "/api/media/local",
    "/api/media/local/{id}",
    "/api/media/local/{id}/hls",
    "/api/media/local/{id}/hls/{variantId}",
    "/api/me",
    "/api/me/rooms",
    "/api/rooms/{id}",
    "/api/admin/users",
    "/api/admin/users/{uid}",
    "/api/admin/rooms",
    "/api/auth/register",
    "/api/auth/login",
    "/api/auth/logout",
    "/api/auth/oidc/login",
    "/api/auth/oidc/callback",
    "/api/auth/oidc/link",
    "/api/account/password",
    "/api/account/display-name",
    "/api/account",
];

/// Every named request/response type in the spec.
const EXPECTED_SCHEMAS: &[&str] = &[
    "MeUser",
    "MeResponse",
    "MyRoomRow",
    "MyRoomsResponse",
    "RegisterRequest",
    "LoginRequest",
    "AuthUser",
    "PasswordRequest",
    "DisplayNameRequest",
    "DisplayNameResponse",
    "DeleteAccountRequest",
    "DeleteRequest",
    "PatchUser",
    "AdminUserRow",
    "ListQuery",
    "AdminRoomRow",
    "MediaCheckRequest",
    "CheckSuccess",
    "CheckFailure",
    "CallbackQuery",
    "ProviderSelect",
    "LocalQuery",
    "HlsQuery",
    "PlaybackMode",
    "OwnerKind",
];

#[tokio::test]
async fn api_json_serves_title_and_crate_version() {
    let doc = spec().await;
    assert_eq!(doc["info"]["title"], serde_json::json!("bakasync"));
    assert_eq!(
        doc["info"]["version"],
        serde_json::json!(env!("CARGO_PKG_VERSION"))
    );
    assert_eq!(doc["openapi"], serde_json::json!("3.1.0"));
}

#[tokio::test]
async fn api_json_lists_every_route_table_path() {
    let doc = spec().await;
    let paths = doc["paths"].as_object().expect("paths must be an object");
    assert_eq!(paths.len(), EXPECTED_PATHS.len(), "unexpected path count");
    for path in EXPECTED_PATHS {
        assert!(paths.contains_key(*path), "missing path {path}");
    }
}

#[tokio::test]
async fn api_json_registers_request_and_response_components() {
    let doc = spec().await;
    let schemas = doc["components"]["schemas"]
        .as_object()
        .expect("components.schemas must be an object");
    for name in EXPECTED_SCHEMAS {
        assert!(schemas.contains_key(*name), "missing schema {name}");
    }
}
