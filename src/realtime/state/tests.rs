use super::*;

fn sample_state() -> RoomState {
    create_room_state("room-1", "owner-1", OwnerKind::User, 1_700_000_000_000)
}

#[test]
fn create_sets_owner_creator_and_counters() {
    let s = sample_state();
    assert_eq!(s.owner_id, "owner-1");
    assert_eq!(s.owner_kind, OwnerKind::User);
    assert_eq!(s.creator.id, "owner-1");
    assert_eq!(s.creator.kind, OwnerKind::User);
    assert_eq!(s.generation, 1);
    assert_eq!(s.structural_revision, 1);
    assert!(s.playlist.is_empty());
    assert!(s.participants.is_empty());
    assert!(s.action_log.is_empty());
    assert_eq!(s.youtube_iframe, None, "override unset by default");
    assert!(
        !s.permanent,
        "new rooms start temporary until claimed custom"
    );
    assert_eq!(
        s.empty_since_ms,
        Some(1_700_000_000_000),
        "created with no participants: empty from the start"
    );
}

#[test]
fn youtube_iframe_effective_prefers_override() {
    let mut s = sample_state();
    assert!(!youtube_iframe_effective(&s, false));
    assert!(youtube_iframe_effective(&s, true));
    s.youtube_iframe = Some(true);
    assert!(youtube_iframe_effective(&s, false));
    s.youtube_iframe = Some(false);
    assert!(!youtube_iframe_effective(&s, true));
}

#[test]
fn action_log_is_bounded_oldest_first() {
    let mut s = sample_state();
    for i in 0..5 {
        append_action_log(&mut s, ActionLogEntry::new(&format!("e{i}"), None, i), 3);
    }
    let actions: Vec<&str> = s.action_log.iter().map(|e| e.action.as_str()).collect();
    assert_eq!(actions, vec!["e2", "e3", "e4"]);
}

#[test]
fn add_remove_participant_leaves_owner_alone() {
    let mut s = sample_state();
    add_participant(&mut s, "owner-1", Participant::new(Role::Owner, 10), 11);
    assert_eq!(s.empty_since_ms, None, "join clears the empty age");
    add_participant(&mut s, "guest-1", Participant::new(Role::Guest, 12), 13);
    assert_eq!(s.participants.len(), 2);
    let removed = remove_participant(&mut s, "owner-1", 14);
    assert_eq!(removed.map(|p| p.role), Some(Role::Owner));
    assert_eq!(s.owner_id, "owner-1", "presence must not move ownership");
    assert_eq!(s.empty_since_ms, None, "one member left: still not empty");
    assert_eq!(remove_participant(&mut s, "nobody", 15), None);
    assert_eq!(s.empty_since_ms, None, "miss changes nothing");
    remove_participant(&mut s, "guest-1", 16);
    assert_eq!(
        s.empty_since_ms,
        Some(16),
        "last leave stamps the empty age"
    );
}

#[test]
fn old_records_without_display_name_still_parse() {
    // Pre-SYNC-150 Valkey JSON has no displayName field.
    let json = serde_json::json!({
        "id": "room-1",
        "ownerId": "owner-1",
        "ownerKind": "user",
        "ownerUpdatedAt": 1,
        "creator": {"id": "owner-1", "kind": "user"},
        "playlist": [],
        "currentIndex": 0,
        "playback": {"paused": true, "playbackRate": 1.0, "timelineAnchorMs": 0,
            "serverNowMs": 0, "videoLoop": "off", "playlistLoop": "off"},
        "participants": {},
        "actionLog": [],
        "roomSecurity": {"joinPasswordEnabled": false, "admissionVersion": 1,
            "defaultJoinRole": "guest"},
        "updatedAt": 1,
        "generation": 1,
        "structuralRevision": 1,
        "revision": 0,
    });
    let state: RoomState = serde_json::from_value(json).expect("old record parses");
    assert_eq!(state.display_name, None);
}

#[test]
fn old_records_without_youtube_iframe_still_parse() {
    // Pre-SYNC-115 Valkey JSON has no youtubeIframe field.
    let json = serde_json::json!({
        "id": "room-1",
        "ownerId": "owner-1",
        "ownerKind": "user",
        "ownerUpdatedAt": 1,
        "creator": {"id": "owner-1", "kind": "user"},
        "playlist": [],
        "currentIndex": 0,
        "playback": {"paused": true, "playbackRate": 1.0, "timelineAnchorMs": 0,
            "serverNowMs": 0, "videoLoop": "off", "playlistLoop": "off"},
        "participants": {},
        "actionLog": [],
        "roomSecurity": {"joinPasswordEnabled": false, "admissionVersion": 1,
            "defaultJoinRole": "guest"},
        "updatedAt": 1,
        "generation": 1,
        "structuralRevision": 1,
        "revision": 0,
    });
    let state: RoomState = serde_json::from_value(json).expect("old record parses");
    assert_eq!(state.youtube_iframe, None);
}

#[test]
fn old_records_without_permanence_still_parse() {
    // Pre-SYNC-160 Valkey JSON has no permanent / emptySinceMs fields.
    let json = serde_json::json!({
        "id": "my-room",
        "ownerId": "owner-1",
        "ownerKind": "user",
        "ownerUpdatedAt": 1,
        "creator": {"id": "owner-1", "kind": "user"},
        "playlist": [],
        "currentIndex": 0,
        "playback": {"paused": true, "playbackRate": 1.0, "timelineAnchorMs": 0,
            "serverNowMs": 0, "videoLoop": "off", "playlistLoop": "off"},
        "participants": {},
        "actionLog": [],
        "roomSecurity": {"joinPasswordEnabled": false, "admissionVersion": 1,
            "defaultJoinRole": "guest"},
        "updatedAt": 1,
        "generation": 1,
        "structuralRevision": 1,
        "revision": 0,
    });
    let state: RoomState = serde_json::from_value(json).expect("old record parses");
    assert!(!state.permanent, "serde default backfills false");
    assert_eq!(state.empty_since_ms, None, "serde default backfills None");
    // SYNC-186: permanence is the flag only; no slug migration rule.
    assert!(!is_permanent(&state));
    let mut flagged = state.clone();
    flagged.permanent = true;
    assert!(is_permanent(&flagged));
}

#[test]
fn json_round_trip_uses_camel_case_names() {
    let mut s = sample_state();
    s.owner_kind = OwnerKind::Anonymous;
    add_participant(
        &mut s,
        "u1",
        Participant {
            role: Role::Moderator,
            username: Some("mo".to_owned()),
            avatar_style: None,
            connected_at: 42,
            presence: PresenceFields::default(),
        },
        43,
    );
    append_action_log(
        &mut s,
        ActionLogEntry::new("room.created", Some("u1"), 44),
        500,
    );
    // Secret material serializes only when present (server-side Valkey
    // JSON); populate it here so the name assertions below hold.
    s.room_security.join_password_enabled = true;
    s.youtube_iframe = Some(true);
    s.room_security.join_password_updated_at = Some(45);
    s.room_security.join_password_hash = Some("$argon2id$v=19$test".to_owned());
    s.room_security.join_password_salt = Some("dGVzdA".to_owned());
    s.display_name = Some("Lounge".to_owned());
    s.permanent = true;
    s.empty_since_ms = Some(45);

    let json = serde_json::to_string(&s).expect("serialize room state");
    for name in [
        "id",
        "ownerId",
        "ownerKind",
        "ownerUpdatedAt",
        "creator",
        "playlist",
        "currentIndex",
        "playback",
        "paused",
        "playbackRate",
        "timelineAnchorMs",
        "serverNowMs",
        "videoLoop",
        "playlistLoop",
        "participants",
        "connectedAt",
        "actionLog",
        "actorId",
        "roomSecurity",
        "joinPasswordEnabled",
        "joinPasswordUpdatedAt",
        "admissionVersion",
        "defaultJoinRole",
        "joinPasswordHash",
        "joinPasswordSalt",
        "youtubeIframe",
        "displayName",
        "permanent",
        "emptySinceMs",
        "updatedAt",
        "generation",
        "structuralRevision",
        "revision",
    ] {
        assert!(json.contains(&format!("\"{name}\"")), "missing {name}");
    }
    assert!(!json.contains("owner_id"), "snake_case leaked");
    // SYNC-186: the persisted record holds the internal id only, no slug.
    assert!(!json.contains("\"roomId\""), "slug leaked as roomId");
    assert!(!json.contains("\"slug\""), "slug leaked");

    let back: RoomState = serde_json::from_str(&json).expect("deserialize room state");
    // `slug` is `skip` (in-memory only), so it does not round-trip.
    assert!(back.slug.is_empty(), "slug must not persist");
    let mut s_noslug = s.clone();
    s_noslug.slug = String::new();
    assert_eq!(back, s_noslug);
}
