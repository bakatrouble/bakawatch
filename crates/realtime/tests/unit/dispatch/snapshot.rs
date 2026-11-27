use bakawatch_realtime::dispatch::snapshot::*;
use bakawatch_schema::instant::from_unix_millis;
use bakawatch_schema::room::create_room_state;
use bakawatch_schema::room::{ActionLogEntry, OwnerKind, RoomState};
use bakawatch_schema::shared::room::snapshot::RoomSnapshotPayload;
use bakawatch_schema::ws::ServerMessage;

/// The typed `room:snapshot` payload for `state`.
fn snapshot(state: &RoomState, youtube_iframe_default: bool) -> RoomSnapshotPayload {
    let ServerMessage::RoomSnapshot(message) =
        build_snapshot_message(state, youtube_iframe_default)
    else {
        panic!("expected room:snapshot");
    };
    message.payload
}

#[test]
fn snapshot_never_contains_password_hash_or_salt() {
    let mut s = create_room_state("room-1", "owner-1", OwnerKind::User, 100);
    bakawatch_realtime::identity::argon::set_join_password(&mut s, "s3cret-password", 101)
        .expect("set password");
    let text = build_snapshot_message(&s, false).into_text();
    for leaked in ["joinPasswordHash", "joinPasswordSalt"] {
        assert!(!text.contains(leaked), "secret leaked: {leaked}");
    }
    assert!(text.contains("joinPasswordEnabled"));
    assert!(text.contains("\"type\":\"room:snapshot\""));
}

#[test]
fn snapshot_carries_permanent() {
    let mut s = create_room_state("room-1", "owner-1", OwnerKind::User, 100);
    // Custom slug: effectively permanent even without the flag.
    assert!(snapshot(&s, false).permanent);
    // Random shape: the flag decides.
    s.room_id = bakawatch_store::slugs::generate_random_slug();
    assert!(!snapshot(&s, false).permanent);
    s.permanent = true;
    assert!(snapshot(&s, false).permanent);
}

#[test]
fn snapshot_carries_display_name_null_when_unset() {
    use bakawatch_realtime::room::display_name::set_display_name;
    let mut s = create_room_state("room-1", "owner-1", OwnerKind::User, 100);
    assert!(snapshot(&s, false).display_name.is_none());
    set_display_name(&mut s, Some("Lounge"), 101).expect("set");
    assert_eq!(snapshot(&s, false).display_name.as_deref(), Some("Lounge"));
}

#[test]
fn snapshot_carries_item_author_when_stamped() {
    let mut s = create_room_state("room-1", "owner-1", OwnerKind::User, 100);
    s.playlist.push(bakawatch_schema::room::PlaylistItem {
        sponsor_segments: Vec::new(),
        chapters: Vec::new(),
        id: "item-1".to_owned(),
        name: "Some Video".to_owned(),
        source_kind: bakawatch_schema::room::ItemSourceKind::RemoteUrl,
        playback_mode: "direct".to_owned(),
        source_url: "https://example.com/v.mp4".to_owned(),
        playable_url: "https://example.com/v.mp4".to_owned(),
        ingest_status: "ready".to_owned(),
        author: Some("Some Channel".to_owned()),
        ..Default::default()
    });
    let playlist = snapshot(&s, false).state.playlist;
    assert_eq!(playlist[0].author.as_deref(), Some("Some Channel"));
}

#[test]
fn snapshot_action_log_is_newest_first() {
    let mut s = create_room_state("room-1", "owner-1", OwnerKind::User, 100);
    for i in 0..3 {
        bakawatch_realtime::room::state::append_action_log(
            &mut s,
            ActionLogEntry::new(&format!("e{i}"), None, from_unix_millis(i)),
            500,
        );
    }
    let actions: Vec<String> = snapshot(&s, false)
        .action_log
        .into_iter()
        .map(|entry| entry.action)
        .collect();
    assert_eq!(actions, vec!["e2", "e1", "e0"]);
}

#[test]
fn snapshot_carries_effective_youtube_iframe() {
    use bakawatch_realtime::room::security::set_youtube_iframe;
    let mut s = create_room_state("room-1", "owner-1", OwnerKind::User, 100);
    // No override: the server default shines through.
    let snap = snapshot(&s, true);
    assert!(snap.youtube_iframe);
    assert!(snap.youtube_iframe_override.is_none());
    // An override wins over the default either way.
    set_youtube_iframe(&mut s, Some(false), 101);
    let snap = snapshot(&s, true);
    assert!(!snap.youtube_iframe);
    assert_eq!(snap.youtube_iframe_override, Some(false));
}
