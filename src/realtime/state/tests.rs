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
    add_participant(&mut s, "guest-1", Participant::new(Role::Guest, 12), 13);
    assert_eq!(s.participants.len(), 2);
    let removed = remove_participant(&mut s, "owner-1", 14);
    assert_eq!(removed.map(|p| p.role), Some(Role::Owner));
    assert_eq!(s.owner_id, "owner-1", "presence must not move ownership");
    assert_eq!(remove_participant(&mut s, "nobody", 15), None);
}

#[test]
fn old_records_without_display_name_still_parse() {
    // Pre-SYNC-150 Valkey JSON has no displayName field.
    let json = serde_json::json!({
        "roomId": "room-1",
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
        "roomId": "room-1",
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

    let json = serde_json::to_string(&s).expect("serialize room state");
    for name in [
        "roomId",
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
        "updatedAt",
        "generation",
        "structuralRevision",
        "revision",
    ] {
        assert!(json.contains(&format!("\"{name}\"")), "missing {name}");
    }
    assert!(!json.contains("owner_id"), "snake_case leaked");

    let back: RoomState = serde_json::from_str(&json).expect("deserialize room state");
    assert_eq!(back, s);
}
