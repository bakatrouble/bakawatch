use super::*;
use crate::realtime::gate;
use crate::realtime::state::{OwnerKind, Role, create_room_state};

const UUID: &str = "550e8400-e29b-41d4-a716-446655440000";

fn ctx<'a>(actor: Option<&'a str>) -> PlaylistCtx<'a> {
    PlaylistCtx {
        actor_id: actor,
        now_ms: 1_700_000_000_000,
        playlist_limit: 50,
        action_log_limit: 500,
    }
}

fn payload() -> Value {
    json!({
        "type": "playlist:add:local",
        "localMediaId": UUID,
        "name": "clip.mp4",
        "mimeType": "video/mp4",
        "sizeBytes": 1024,
        "durationSeconds": 12.5,
    })
}

/// Decode the flat envelope through the C2S struct, then validate —
/// the same path the transport handler takes.
fn decode(payload: &Value) -> Result<ParsedAddLocal, PlaylistCmdError> {
    let msg: crate::ws::schema::c2s_playlist_ingest::PlaylistAddLocalMessage =
        serde_json::from_value(payload.clone()).map_err(|_| PlaylistCmdError::BadPayload)?;
    parse_add_local(&msg)
}

fn state() -> RoomState {
    create_room_state("room-1", "owner-1", OwnerKind::User, 1_700_000_000_000)
}

#[test]
fn add_creates_resolving_local_file_item() {
    let mut s = state();
    let parsed = decode(&payload()).expect("valid payload");
    let before = s.structural_revision;
    let id = add_local(&mut s, &parsed, "owner-1", &ctx(Some("owner-1"))).expect("add");
    let item = s.playlist.iter().find(|i| i.id == id).expect("item kept");
    assert_eq!(item.source_kind, "local_file");
    assert_eq!(item.playback_mode, "relay");
    assert_eq!(item.ingest_status, "resolving");
    assert_eq!(item.extra["localMediaId"], UUID);
    assert_eq!(item.extra["localOriginUserId"], "owner-1");
    assert_eq!(item.extra["localMimeType"], "video/mp4");
    assert_eq!(item.extra["localSizeBytes"], 1024);
    assert_eq!(item.extra["durationSeconds"], 12.5);
    assert_eq!(s.structural_revision, before + 1);
    assert_eq!(s.action_log.len(), 1);
    assert_eq!(s.action_log[0].action, "playlist.add");
}

#[test]
fn ready_flips_resolving_item_to_ready() {
    let mut s = state();
    let parsed = decode(&payload()).expect("valid payload");
    add_local(&mut s, &parsed, "owner-1", &ctx(Some("owner-1"))).expect("add");
    let before = s.structural_revision;
    assert!(apply_local_ready(&mut s, UUID, &ctx(Some("owner-1"))));
    let item = s
        .playlist
        .iter()
        .find(|i| i.extra["localMediaId"] == UUID)
        .expect("item");
    assert_eq!(item.ingest_status, "ready");
    assert_eq!(item.playable_url, format!("/api/media/local/{UUID}"));
    assert!(item.source_url.is_empty(), "source stays empty");
    assert_eq!(item.name, "clip.mp4");
    assert_eq!(item.source_kind, "local_file");
    assert_eq!(item.playback_mode, "relay");
    assert_eq!(s.structural_revision, before + 1);
    assert_eq!(s.action_log.len(), 2);
    // Unknown id flips nothing and writes nothing.
    assert!(!apply_local_ready(
        &mut s,
        "00000000-0000-4000-8000-000000000099",
        &ctx(None)
    ));
    assert_eq!(s.structural_revision, before + 1);
    // An already-ready item does not flip again.
    assert!(!apply_local_ready(&mut s, UUID, &ctx(None)));
}

#[test]
fn ready_leaves_non_local_items_alone() {
    let mut s = state();
    s.playlist.push(super::super::state::PlaylistItem {
        id: "item-0".to_owned(),
        name: "remote".to_owned(),
        source_kind: "url".to_owned(),
        playback_mode: "direct".to_owned(),
        source_url: "https://cdn.example/v.mp4".to_owned(),
        playable_url: "https://cdn.example/v.mp4".to_owned(),
        ingest_status: "ready".to_owned(),
        extra: std::collections::HashMap::new(),
    });
    let before = s.playlist[0].clone();
    assert!(!apply_local_ready(&mut s, UUID, &ctx(None)));
    assert_eq!(s.playlist[0].playable_url, before.playable_url);
    assert_eq!(s.playlist[0].source_url, before.source_url);
    assert_eq!(s.playlist[0].ingest_status, before.ingest_status);
}

#[test]
fn limit_reached_gives_playlist_limit() {
    let mut s = state();
    let c = PlaylistCtx {
        actor_id: Some("owner-1"),
        now_ms: 1_700_000_000_000,
        playlist_limit: 1,
        action_log_limit: 500,
    };
    let parsed = decode(&payload()).expect("valid payload");
    add_local(&mut s, &parsed, "owner-1", &c).expect("first add");
    let err = add_local(&mut s, &parsed, "owner-1", &c).expect_err("limited");
    assert_eq!(err, PlaylistCmdError::Limit);
    assert_eq!(err.code(), "playlist_limit");
}

#[test]
fn invalid_uuid_is_invalid_payload() {
    for bad in [
        payload(),
        json!({"type": "playlist:add:local", "localMediaId": "not-a-uuid", "name": "n", "mimeType": "v", "sizeBytes": 1}),
        json!({"type": "playlist:add:local", "localMediaId": "", "name": "n", "mimeType": "v", "sizeBytes": 1}),
        json!({"type": "playlist:add:local", "name": "n", "mimeType": "v", "sizeBytes": 1}),
    ] {
        let p = bad;
        if p.get("localMediaId")
            .is_some_and(|v| v.as_str() == Some(UUID))
        {
            continue;
        }
        let err = decode(&p).expect_err("bad uuid");
        assert_eq!(err.code(), "invalid_payload", "{p}");
    }
    // Bounds around the valid shape.
    let mut no_name = payload();
    no_name["name"] = json!("   ");
    assert_eq!(
        decode(&no_name).expect_err("blank").code(),
        "invalid_payload"
    );
    let mut bad_mime = payload();
    bad_mime["mimeType"] = json!("");
    assert_eq!(
        decode(&bad_mime).expect_err("mime").code(),
        "invalid_payload"
    );
    let mut bad_size = payload();
    bad_size["sizeBytes"] = json!(0);
    assert_eq!(
        decode(&bad_size).expect_err("size").code(),
        "invalid_payload"
    );
    let mut bad_dur = payload();
    bad_dur["durationSeconds"] = json!(-1.0);
    assert_eq!(decode(&bad_dur).expect_err("dur").code(), "invalid_payload");
}

#[test]
fn guest_is_rejected_by_the_gate() {
    use crate::realtime::dispatch::join::SessionKind;
    for session in [
        SessionKind::Room,
        SessionKind::Player,
        SessionKind::Control,
        SessionKind::Embed,
    ] {
        assert!(!gate::authorize(
            session,
            Role::Guest,
            ADD_LOCAL_MESSAGE_TYPE
        ));
        assert!(gate::authorize(
            session,
            Role::Owner,
            ADD_LOCAL_MESSAGE_TYPE
        ));
        assert!(gate::authorize(
            session,
            Role::Moderator,
            ADD_LOCAL_MESSAGE_TYPE
        ));
    }
}

#[test]
fn name_sanitizer_strips_markup_and_caps_length() {
    assert_eq!(sanitize_media_title("  a  b ").as_deref(), Some("a b"));
    assert_eq!(sanitize_media_title("<b>x</b>").as_deref(), Some("bx/b"));
    assert_eq!(sanitize_media_title("javascript:alert(1)"), None);
    assert_eq!(sanitize_media_title("   "), None);
    let long = "n".repeat(300);
    assert_eq!(sanitize_media_title(&long).map(|s| s.len()), Some(256));
}
