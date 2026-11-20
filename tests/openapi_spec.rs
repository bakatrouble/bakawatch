//! `GET /api.json`: the oas-forge HTTP OpenAPI document (S04, PLAN §3).
//!
//! The document parses as JSON, carries the crate title and version, lists
//! every path in PLAN §2.2, registers the components for the request and
//! response types, documents errors as `application/problem+json` bodies
//! with the real [`bakasync::problem_schema`] shape, and names the
//! `sessionCookie` scheme the protected operations require.
//!
//! `committed_document_matches_annotations` regenerates the document from
//! the current annotations into a temp dir and diffs it against
//! `docs/openapi/openapi.json`: re-run `cargo run --example export_openapi`
//! (and `pnpm gen:api` in `web/`) whenever this fails.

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

fn generated() -> serde_json::Value {
    let dir = tempfile::tempdir().expect("tempdir for regenerated spec");
    let out = dir.path().join("openapi.json");
    oas_forge::Generator::new()
        .input(std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src"))
        .scope("http")
        .output_as(oas_forge::OutputKind::Full, &out)
        .generate()
        .expect("regeneration from annotations succeeds");
    let mut doc: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&out).expect("read regenerated spec"))
            .expect("regenerated spec parses");
    doc["info"]["version"] = serde_json::Value::String(env!("CARGO_PKG_VERSION").to_owned());
    doc
}

fn committed() -> serde_json::Value {
    let path =
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("docs/openapi/openapi.json");
    let mut doc: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).expect("read committed spec"))
            .expect("committed spec parses");
    doc["info"]["version"] = serde_json::Value::String(env!("CARGO_PKG_VERSION").to_owned());
    doc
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
///
/// Gone vs the utoipa document: `CallbackQuery`, `HlsQuery`, `ListQuery`
/// and `LocalQuery` are query-only structs now expanded inline on their
/// operations (no separate components), and `OwnerKind` lives in WS-owned
/// `realtime::state` without an HTTP annotation, so its values are written
/// out on `AdminRoomRow.ownerKind` instead of a component. New: the real
/// problem bodies (`ProblemBody`, `OwnedRoomsProblem`) and the typed
/// admin-rooms page (`AdminRoomsResponse`).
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
    "AdminRoomsResponse",
    "AdminRoomRow",
    "MediaCheckRequest",
    "CheckSuccess",
    "CheckFailure",
    "ProviderSelect",
    "PlaybackMode",
    "ProblemBody",
    "OwnedRoomsProblem",
    "CurrentItem",
];

/// WS message types that must never leak into the HTTP document (the
/// AsyncAPI annotations live in the same crate; scoping keeps them out).
const WS_ONLY_SCHEMAS: &[&str] = &[
    "Playback",
    "RoomControlMessage",
    "RoomControlPayload",
    "PresenceEntry",
    "RoomStateMessage",
    "ParticipantUpdateMessage",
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
    assert_eq!(
        schemas.len(),
        EXPECTED_SCHEMAS.len(),
        "unexpected schema count: {}",
        serde_json::to_string_pretty(&doc["components"]["schemas"]).unwrap_or_default()
    );
    for name in EXPECTED_SCHEMAS {
        assert!(schemas.contains_key(*name), "missing schema {name}");
    }
    for name in WS_ONLY_SCHEMAS {
        assert!(
            !schemas.contains_key(*name),
            "WS type leaked into the HTTP document: {name}"
        );
    }
}

#[tokio::test]
async fn api_json_documents_problem_errors_with_the_real_content_type() {
    let doc = spec().await;
    let mut checked = 0;
    for (path, ops) in doc["paths"].as_object().expect("paths is an object") {
        // Health and readiness are problem-exempt: their 503 stays
        // `application/json` (see `PROBLEM_EXEMPT_PATHS`).
        let exempt = path == "/api/health" || path == "/api/ready";
        for (method, op) in ops.as_object().expect("path item is an object") {
            for (code, response) in op["responses"]
                .as_object()
                .expect("operation has responses")
            {
                let status: u16 = code.parse().unwrap_or(0);
                if status < 400 {
                    continue;
                }
                let content = response["content"]
                    .as_object()
                    .unwrap_or_else(|| panic!("{method} {path} {code} has no content"));
                if exempt {
                    assert!(
                        content.contains_key("application/json")
                            && !content.contains_key("application/problem+json"),
                        "{method} {path} {code} must stay a plain JSON report"
                    );
                    continue;
                }
                assert_eq!(
                    content.keys().collect::<Vec<_>>(),
                    ["application/problem+json"],
                    "{method} {path} {code} must be a problem body"
                );
                let reference = content["application/problem+json"]["schema"]["$ref"]
                    .as_str()
                    .unwrap_or_else(|| panic!("{method} {path} {code} has no schema $ref"));
                assert!(
                    reference == "#/components/schemas/ProblemBody"
                        || reference == "#/components/schemas/OwnedRoomsProblem",
                    "{method} {path} {code} references the real problem shape: {reference}"
                );
                checked += 1;
            }
        }
    }
    assert!(
        checked > 30,
        "expected dozens of problem responses, saw {checked}"
    );
}

#[tokio::test]
async fn api_json_names_the_session_cookie_scheme_and_its_use() {
    let doc = spec().await;
    assert_eq!(
        doc["components"]["securitySchemes"]["sessionCookie"],
        serde_json::json!({
            "type": "apiKey",
            "in": "cookie",
            "name": "bakasync_session",
            "description": "Session cookie set by login and read by every protected operation.",
        })
    );
    // A protected operation requires the scheme; a public one opts out.
    assert_eq!(
        doc["paths"]["/api/me/rooms"]["get"]["security"],
        serde_json::json!([{"sessionCookie": []}])
    );
    assert_eq!(
        doc["paths"]["/api/health"]["get"]["security"],
        serde_json::json!([])
    );
    // Every operation says which it is.
    for (path, ops) in doc["paths"].as_object().expect("paths is an object") {
        for (method, op) in ops.as_object().expect("path item is an object") {
            assert!(
                op.get("security").is_some(),
                "{method} {path} states its security"
            );
        }
    }
}

#[tokio::test]
async fn api_json_has_no_dangling_refs() {
    let doc = spec().await;
    let mut refs = Vec::new();
    fn walk(value: &serde_json::Value, refs: &mut Vec<String>) {
        match value {
            serde_json::Value::Object(map) => {
                for (key, child) in map {
                    if key == "$ref"
                        && let Some(target) = child.as_str()
                    {
                        refs.push(target.to_owned());
                    } else {
                        walk(child, refs);
                    }
                }
            }
            serde_json::Value::Array(items) => {
                for item in items {
                    walk(item, refs);
                }
            }
            _ => {}
        }
    }
    walk(&doc, &mut refs);
    assert!(!refs.is_empty(), "the document should reference schemas");
    for reference in refs {
        let pointer = reference
            .strip_prefix('#')
            .unwrap_or_else(|| panic!("non-local ref: {reference}"));
        assert!(doc.pointer(pointer).is_some(), "dangling ref: {reference}");
    }
}

#[test]
fn committed_document_matches_annotations() {
    assert_eq!(
        committed(),
        generated(),
        "docs/openapi/openapi.json is stale: run `cargo run --example export_openapi`"
    );
}
