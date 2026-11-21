//! `GET /api/openapi.yaml`: the oas-forge HTTP OpenAPI document (S04, PLAN §3).
//!
//! The served document parses as YAML, carries the crate title and version,
//! lists every path in PLAN §2.2, registers the components for the request
//! and response types, documents errors as `application/problem+json` bodies
//! with the real [`bakasync_api::routes::rest::schema::problem`] shape, and names the
//! `sessionCookie` scheme the protected operations require.
//!
//! `committed_document_matches_annotations` regenerates the document from
//! the current annotations into a temp dir and compares it with
//! `crates/api/src/api/docs/openapi.yaml`: `cargo build` rewrites the committed file
//! (and `pnpm gen:api` in `web/`) whenever this fails.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::dbg_macro,
    clippy::todo,
    clippy::unimplemented
)]
// Test-only crate: tests fail loudly on bugs instead of threading typed
// errors everywhere (see `Cargo.toml [lints]`).

use axum::body::Body;
use axum::http::{Request, StatusCode};
use tower::ServiceExt;

use bakasync_api::routes::rest::HealthState;
use bakasync_media::ytdlp::YtDlpMetrics;

fn app() -> axum::Router {
    let state = HealthState::fake(
        false,
        false,
        YtDlpMetrics::default(),
        serde_json::Value::Null,
    );
    bakasync_api::routes::rest::health::router(state).merge(bakasync_api::routes::openapi::router())
}

/// Parses a YAML document into a JSON-shaped value for structural checks.
fn parse_yaml(text: &str) -> serde_json::Value {
    serde_saphyr::from_str(text).expect("document must parse as YAML")
}

async fn spec() -> serde_json::Value {
    let response = app()
        .oneshot(
            Request::builder()
                .uri("/api/openapi.yaml")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
        .await
        .unwrap();
    parse_yaml(std::str::from_utf8(&bytes).expect("/api/openapi.yaml is UTF-8"))
}

/// Maximal scan subtrees of `src`, excluding `excluded` (mirrors build.rs:
/// oas-forge scans directory inputs recursively with no own exclude knob,
/// so the tree is expanded around the generated-docs dir).
fn scan_inputs(src: &std::path::Path, excluded: &std::path::Path) -> Vec<std::path::PathBuf> {
    fn expand(
        dir: &std::path::Path,
        excluded: &std::path::Path,
        out: &mut Vec<std::path::PathBuf>,
    ) {
        if dir == excluded {
            return;
        }
        if excluded.starts_with(dir) {
            let mut children: Vec<std::path::PathBuf> = std::fs::read_dir(dir)
                .expect("src tree must be readable")
                .filter_map(Result::ok)
                .map(|entry| entry.path())
                .collect();
            children.sort();
            for child in children {
                if child.is_dir() {
                    expand(&child, excluded, out);
                } else {
                    out.push(child);
                }
            }
        } else {
            out.push(dir.to_path_buf());
        }
    }

    let mut inputs = Vec::new();
    expand(src, excluded, &mut inputs);
    inputs
}

fn generated() -> serde_json::Value {
    let dir = tempfile::tempdir().expect("tempdir for regenerated spec");
    let out = dir.path().join("openapi.yaml");
    // Mirrors build.rs: scan `src` except the generated-docs dir (oas-forge
    // only excludes each run's own output, so the sibling document would
    // otherwise count as an extra spec root), plus `crates/api/src` (also
    // expanded around the docs dir, which now lives there), `crates/media/src`,
    // `crates/ws/src`, `crates/store/src`, and `crates/domain/src` where the SYNC-205/206/207/208
    // splits moved annotated types (api, then media, then ws, then store,
    // then domain, preserving the old relative order).
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let docs = root.join("crates/api/src/routes/docs");
    let mut generator = oas_forge::Generator::new();
    for input in scan_inputs(&root.join("src"), &docs) {
        generator = generator.input(input);
    }
    for input in scan_inputs(&root.join("crates/api/src"), &docs) {
        generator = generator.input(input);
    }
    for extra in [
        root.join("crates/media/src"),
        root.join("crates/ws/src"),
        root.join("crates/store/src"),
        root.join("crates/domain/src"),
    ] {
        if extra.is_dir() {
            generator = generator.input(extra);
        }
    }
    generator
        .scope("http")
        .output_as(oas_forge::OutputKind::Full, &out)
        .generate()
        .expect("regeneration from annotations succeeds");
    parse_yaml(&std::fs::read_to_string(&out).expect("read regenerated spec"))
}

fn committed() -> serde_json::Value {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("crates/api/src/routes/docs/openapi.yaml");
    parse_yaml(&std::fs::read_to_string(&path).expect("read committed spec"))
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
    "/api/rooms/{id}/settings",
    "/api/rooms/{id}/participants/{userId}/role",
    "/api/rooms/{id}/playlist/items",
    "/api/rooms/{id}/playlist/items/local",
    "/api/rooms/{id}/playlist/items/{itemId}",
    "/api/rooms/{id}/playlist/items/{itemId}/retry",
    "/api/rooms/{id}/playlist/items/{itemId}/move",
    "/api/rooms/{id}/playlist/import",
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
/// problem body (`ProblemBody`), the typed admin-rooms page
/// (`AdminRoomsResponse`), the typed health and readiness reports
/// (`HealthResponse`, `HealthYtDlp`, `YtDlpMetricsBody`, `ReadyResponse`),
/// and the named `{ok: true}` bodies (`LogoutResponse`, `UnlinkResponse`,
/// `DeleteAccountResponse`). SYNC-194 shares structs across WS and REST:
/// `Credentials` covers register/login, `DisplayNameBody` covers the
/// display-name request/response, `AnonymousIdentity` nests the anonymous
/// pair, `ImportOutcome` nests the import result, and `RoomStateView` plus
/// `PlaybackPosition` nest the playlist/position slice.
const EXPECTED_SCHEMAS: &[&str] = &[
    "MeUser",
    "MeResponse",
    "HealthResponse",
    "HealthYtDlp",
    "YtDlpMetricsBody",
    "ReadyResponse",
    "MyRoomRow",
    "MyRoomsResponse",
    "Credentials",
    "AuthUser",
    "LogoutResponse",
    "PasswordRequest",
    "DisplayNameBody",
    "DeleteAccountRequest",
    "DeleteAccountResponse",
    "DeleteRequest",
    "ParticipantRoleRequest",
    "PatchUser",
    "AdminUserRow",
    "AdminRoomsResponse",
    "AdminRoomRow",
    "CheckSuccess",
    "CheckFailure",
    "ProviderSelect",
    "UnlinkResponse",
    "PlaybackMode",
    "AnonymousIdentity",
    "AddUrlRequest",
    "AddLocalRequest",
    "RenameRequest",
    "MoveRequest",
    "ImportRequest",
    "PlaylistAuthBody",
    "PlaylistItem",
    "PlaylistStateResponse",
    "RoomStateView",
    "PlaybackPosition",
    "AddedItemView",
    "EntryIssueView",
    "ImportOutcome",
    "ImportResponse",
    "ProblemBody",
    "CurrentItem",
    "RoomSettingsPatch",
    "RoomSnapshotPayload",
    "ActionLogSnapshotEntry",
    "LoopMode",
    "Participant",
    "Playback",
    "PresenceFields",
    "Role",
    "RoomSecurityPublic",
    "SeekPreview",
    "ViewerMediaPreference",
];

/// WS message types that must never leak into the HTTP document (the
/// AsyncAPI annotations live in the same crate; scoping keeps them out).
/// `Playback` is the one exception: it is a shared domain type embedded in
/// the `room:snapshot` payload, which `PATCH /api/rooms/{id}/settings`
/// returns as its 200 body — so the HTTP document references it too.
const WS_ONLY_SCHEMAS: &[&str] = &[
    "RoomControlMessage",
    "RoomControlPayload",
    "PresenceEntry",
    "RoomStateMessage",
    "ParticipantUpdateMessage",
];

#[tokio::test]
async fn openapi_yaml_serves_title_and_crate_version() {
    let doc = spec().await;
    assert_eq!(doc["info"]["title"], serde_json::json!("bakasync"));
    assert_eq!(
        doc["info"]["version"],
        serde_json::json!(env!("CARGO_PKG_VERSION"))
    );
    assert_eq!(doc["openapi"], serde_json::json!("3.1.0"));
}

#[tokio::test]
async fn openapi_yaml_lists_every_route_table_path() {
    let doc = spec().await;
    let paths = doc["paths"].as_object().expect("paths must be an object");
    assert_eq!(paths.len(), EXPECTED_PATHS.len(), "unexpected path count");
    for path in EXPECTED_PATHS {
        assert!(paths.contains_key(*path), "missing path {path}");
    }
}

#[tokio::test]
async fn openapi_yaml_registers_request_and_response_components() {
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
async fn openapi_yaml_documents_problem_errors_with_the_real_content_type() {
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
                    reference == "#/components/schemas/ProblemBody",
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
async fn openapi_yaml_names_the_session_cookie_scheme_and_its_use() {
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
async fn openapi_yaml_has_no_dangling_refs() {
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
        "crates/api/src/routes/docs/openapi.yaml is stale: run `cargo build` to regenerate"
    );
}
