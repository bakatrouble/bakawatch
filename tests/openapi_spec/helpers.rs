//! Shared plumbing for the `openapi_spec` scenarios: the served document,
//! its regeneration from annotations, and the expected path/schema tables.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use tower::ServiceExt;

use bakawatch_api::routes::transport::health::HealthState;
use bakawatch_schema::http::system::YtDlpMetrics;

pub(crate) fn app() -> axum::Router {
    let state = HealthState::fake(false, false, YtDlpMetrics::default(), None);
    axum::Router::new().nest(
        "/api",
        bakawatch_api::routes::transport::health::router(state).merge(bakawatch::openapi::router()),
    )
}

/// Parses a YAML document into a JSON-shaped value for structural checks.
pub(crate) fn parse_yaml(text: &str) -> serde_json::Value {
    serde_saphyr::from_str(text).expect("document must parse as YAML")
}

pub(crate) async fn spec() -> serde_json::Value {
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
pub(crate) fn scan_inputs(
    src: &std::path::Path,
    excluded: &std::path::Path,
) -> Vec<std::path::PathBuf> {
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

pub(crate) fn generated() -> serde_json::Value {
    let dir = tempfile::tempdir().expect("tempdir for regenerated spec");
    let out = dir.path().join("openapi.yaml");
    // Mirrors build.rs: scan `src` except the generated-docs dir (oas-forge
    // only excludes each run's own output, so the sibling document would
    // otherwise count as an extra spec root), plus `crates/api/src`,
    // `crates/media/src`,
    // `crates/ws/src`, `crates/store/src`, and `crates/schema/src` holding
    // annotated types (api, then media, then ws, then store, then schema,
    // preserving the relative order).
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let docs = root.join("src/docs");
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
        root.join("crates/realtime/src"),
        root.join("crates/schema/src"),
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

pub(crate) fn committed() -> serde_json::Value {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/docs/openapi.yaml");
    parse_yaml(&std::fs::read_to_string(&path).expect("read committed spec"))
}

/// Every path served by the HTTP router.
pub(crate) const EXPECTED_PATHS: &[&str] = &[
    "/api/health",
    "/api/ready",
    "/api/media/check",
    "/api/media/proxy/{token}",
    "/api/media/local",
    "/api/media/local/{id}",
    "/api/thumbnails/{key}",
    "/api/auth/policy",
    "/api/me",
    "/api/me/rooms",
    "/api/rooms",
    "/api/rooms/{id}",
    "/api/rooms/{id}/settings",
    "/api/rooms/{id}/participants/{userId}/role",
    "/api/rooms/{id}/participants/{userId}/kick",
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
/// Gone vs the utoipa document: `CallbackQuery`, `ListQuery`
/// and `LocalQuery` are query-only structs now expanded inline on their
/// operations (no separate components), and `OwnerKind` lives in WS-owned
/// `realtime::state` without an HTTP annotation, so its values are written
/// out on `AdminRoomRow.ownerKind` instead of a component. New: the real
/// problem body (`ProblemBody`), the typed admin-rooms page
/// (`AdminRoomsResponse`), the typed health and readiness reports
/// (`HealthResponse`, `HealthYtDlp`, `YtDlpMetrics`, `ReadyResponse`),
/// and the named `{ok: true}` bodies (`LogoutResponse`, `UnlinkResponse`,
/// `DeleteAccountResponse`). Shared structs across WS and REST:
/// `Credentials` covers register/login, `DisplayNameBody` covers the
/// display-name request/response, `AnonymousIdentity` nests the anonymous
/// pair, `ImportOutcome` nests the import result, and `RoomStateView` plus
/// `PlaybackPosition` nest the playlist/position slice.
pub(crate) const EXPECTED_SCHEMAS: &[&str] = &[
    "AuthPolicy",
    "MeUser",
    "MeResponse",
    "HealthResponse",
    "HealthYtDlp",
    "RateLimitSnapshot",
    "RateLimitLimits",
    "LimitRejections",
    "YtDlpMetrics",
    "ReadyResponse",
    "ValkeyStatus",
    "LoginMethod",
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
    "CreateRoomRequest",
    "CreateRoomResponse",
    "ParticipantRoleRequest",
    "ParticipantKickRequest",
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
    "MoveRequest",
    "ImportRequest",
    "PlaylistAuthBody",
    "PlaylistChapter",
    "MediaStream",
    "TextTrack",
    "TrackKind",
    "AudioTrack",
    "AdminIdentityLink",
    "PlaylistItem",
    "SponsorSegment",
    "SponsorCategory",
    "SponsorActionType",
    "ItemSourceKind",
    "SponsorMode",
    "SponsorBlockPatch",
    "SponsorPlayback",
    "PendingSkip",
    "SkipRecord",
    "SponsorBlockView",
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
    "ActionLogDetail",
    "OwnershipTransferredDetail",
    "TransferReason",
    "ParticipantTargetDetail",
    "PlaybackPauseDetail",
    "PlaybackSeekDetail",
    "PlaybackRateDetail",
    "PlaybackSkipDetail",
    "PlaybackSkipCancelledDetail",
    "PlaybackSkipUndoneDetail",
    "PlaybackWaitStartDetail",
    "PlaybackWaitEndDetail",
    "WaitEndReason",
    "PlaylistAddDetail",
    "PlaylistResolveDetail",
    "ResolveStatus",
    "PlaylistReorderDetail",
    "PlaylistItemDetail",
    "PlaylistAdvanceDetail",
    "AdvanceReason",
    "PlaylistItemErrorDetail",
    "PlaylistItemDurationDetail",
    "PlaylistItemTitleDetail",
    "Participant",
    "Playback",
    "PlaybackWait",
    "PresenceFields",
    "Role",
    "SiteRole",
    "OwnerKind",
    "RoomSecurityPublic",
    "CursorPointer",
    "SeekPreview",
    "StallNotice",
    "ViewerMediaPreference",
];

/// WS message types that must never leak into the HTTP document (the
/// AsyncAPI annotations live in the same crate; scoping keeps them out).
/// `Playback` is the one exception: it is a shared domain type embedded in
/// the `room:snapshot` payload, which `PATCH /api/rooms/{id}/settings`
/// returns as its 200 body — so the HTTP document references it too.
pub(crate) const WS_ONLY_SCHEMAS: &[&str] = &[
    "RoomControlMessage",
    "RoomControlPayload",
    "PresenceEntry",
    "RoomStateMessage",
    "ParticipantUpdateMessage",
];
