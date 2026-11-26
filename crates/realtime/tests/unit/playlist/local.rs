use bakawatch_realtime::playlist::cmd::PlaylistCmdError;
use bakawatch_realtime::playlist::cmd::PlaylistCtx;
use bakawatch_realtime::playlist::local::*;
use bakawatch_realtime::room::gate;
use bakawatch_schema::room::RoomState;
use bakawatch_schema::room::create_room_state;
use bakawatch_schema::room::{OwnerKind, Role};

const UUID: &str = "550e8400-e29b-41d4-a716-446655440000";

fn ctx(actor: Option<&str>) -> PlaylistCtx<'_> {
    PlaylistCtx {
        actor_id: actor,
        now_ms: 1_700_000_000_000,
        playlist_limit: 50,
        action_log_limit: 500,
    }
}

fn params() -> AddLocalParams {
    AddLocalParams {
        local_media_id: UUID.to_owned(),
        name: "clip.mp4".to_owned(),
        mime_type: "video/mp4".to_owned(),
        size_bytes: 1024,
        duration_seconds: Some(12.5),
    }
}

/// Validate the transport-neutral params — the same path the REST handler
/// takes (the socket that decodes its C2S struct into this shape).
fn decode(params: &AddLocalParams) -> Result<ParsedAddLocal, PlaylistCmdError> {
    parse_add_local(params)
}

fn state() -> RoomState {
    create_room_state("room-1", "owner-1", OwnerKind::User, 1_700_000_000_000)
}

#[test]
fn add_creates_resolving_local_file_item() {
    let mut s = state();
    let parsed = decode(&params()).expect("valid payload");
    let before = s.structural_revision;
    let id = add_local(&mut s, &parsed, "owner-1", &ctx(Some("owner-1"))).expect("add");
    let item = s.playlist.iter().find(|i| i.id == id).expect("item kept");
    assert_eq!(
        item.source_kind,
        bakawatch_schema::room::ItemSourceKind::LocalFile
    );
    assert_eq!(item.playback_mode, "relay");
    assert_eq!(item.ingest_status, "resolving");
    assert_eq!(item.local_media_id.as_deref(), Some(UUID));
    assert_eq!(item.local_origin_user_id.as_deref(), Some("owner-1"));
    assert_eq!(item.local_mime_type.as_deref(), Some("video/mp4"));
    assert_eq!(item.local_size_bytes, Some(1024));
    assert_eq!(item.duration_seconds, Some(12.5));
    assert_eq!(s.structural_revision, before + 1);
    assert_eq!(s.action_log.len(), 1);
    assert_eq!(s.action_log[0].action, "playlist.add");
}

#[test]
fn ready_flips_resolving_item_to_ready() {
    let mut s = state();
    let parsed = decode(&params()).expect("valid payload");
    add_local(&mut s, &parsed, "owner-1", &ctx(Some("owner-1"))).expect("add");
    let before = s.structural_revision;
    assert!(apply_local_ready(&mut s, UUID, &ctx(Some("owner-1"))));
    let item = s
        .playlist
        .iter()
        .find(|i| i.local_media_id.as_deref() == Some(UUID))
        .expect("item");
    assert_eq!(item.ingest_status, "ready");
    assert_eq!(item.playable_url, format!("/api/media/local/{UUID}"));
    assert!(item.source_url.is_empty(), "source stays empty");
    assert_eq!(item.name, "clip.mp4");
    assert_eq!(
        item.source_kind,
        bakawatch_schema::room::ItemSourceKind::LocalFile
    );
    assert_eq!(item.playback_mode, "relay");
    // The provider's ready is a resolver write-back: it bumps the structural
    // revision once, so clients order the playlist frame after it.
    assert_eq!(s.structural_revision, before + 1);
    assert_eq!(s.action_log.len(), 2);
    // Unknown id flips nothing and writes nothing.
    assert!(!apply_local_ready(
        &mut s,
        "00000000-0000-4000-8000-000000000099",
        &ctx(None)
    ));
    assert_eq!(
        s.structural_revision,
        before + 1,
        "an unknown id writes nothing"
    );
    // An already-ready item does not flip again.
    assert!(!apply_local_ready(&mut s, UUID, &ctx(None)));
}

#[test]
fn ready_leaves_non_local_items_alone() {
    let mut s = state();
    s.playlist.push(bakawatch_schema::room::PlaylistItem {
        sponsor_segments: Vec::new(),
        chapters: Vec::new(),
        id: "item-0".to_owned(),
        name: "remote".to_owned(),
        source_kind: bakawatch_schema::room::ItemSourceKind::RemoteUrl,
        playback_mode: "direct".to_owned(),
        source_url: "https://cdn.example/v.mp4".to_owned(),
        playable_url: "https://cdn.example/v.mp4".to_owned(),
        ingest_status: "ready".to_owned(),
        ..Default::default()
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
    let parsed = decode(&params()).expect("valid payload");
    add_local(&mut s, &parsed, "owner-1", &c).expect("first add");
    let err = add_local(&mut s, &parsed, "owner-1", &c).expect_err("limited");
    assert_eq!(err, PlaylistCmdError::Limit);
    assert_eq!(err.code(), "playlist_limit");
}

#[test]
fn invalid_uuid_is_invalid_payload() {
    for bad_id in ["not-a-uuid", "", "550e8400-e29b-41d4-a716"] {
        let mut p = params();
        p.local_media_id = bad_id.to_owned();
        assert_eq!(
            decode(&p).expect_err("bad uuid").code(),
            "invalid_payload",
            "{bad_id}"
        );
    }
    // Bounds around the valid shape.
    let mut no_name = params();
    no_name.name = "   ".to_owned();
    assert_eq!(
        decode(&no_name).expect_err("blank").code(),
        "invalid_payload"
    );
    let mut bad_mime = params();
    bad_mime.mime_type = String::new();
    assert_eq!(
        decode(&bad_mime).expect_err("mime").code(),
        "invalid_payload"
    );
    let mut bad_size = params();
    bad_size.size_bytes = 0;
    assert_eq!(
        decode(&bad_size).expect_err("size").code(),
        "invalid_payload"
    );
    let mut bad_dur = params();
    bad_dur.duration_seconds = Some(-1.0);
    assert_eq!(decode(&bad_dur).expect_err("dur").code(), "invalid_payload");
}

#[test]
fn add_local_left_the_socket_but_keeps_its_gate() {
    use bakawatch_realtime::dispatch::join::SessionKind;
    // `playlist:add:local` moved to REST: the WS gate no longer classifies
    // it, and the REST path reuses the same mutation permission through
    // `authorize_playlist_mutation` (covered in tests/playlist_rest.rs).
    assert_eq!(gate::op_class_for("playlist:add:local"), None);
    assert!(gate::can_mutate(SessionKind::Room, Role::Owner));
    assert!(gate::can_mutate(SessionKind::Room, Role::Moderator));
    assert!(!gate::can_mutate(SessionKind::Room, Role::Guest));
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
