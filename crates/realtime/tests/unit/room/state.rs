use bakawatch_schema::instant::from_unix_millis;
use bakawatch_schema::room::{
    ActionLogEntry, OwnerKind, Participant, PlaylistItem, PresenceFields, Role, RoomState,
    create_room_state,
};
use bakawatch_store::repos::rooms::is_permanent;

fn sample_state() -> RoomState {
    create_room_state("room-1", "owner-1", OwnerKind::User, 1_700_000_000_000)
}

#[test]
fn create_sets_creator_as_offline_owner() {
    let s = sample_state();
    assert_eq!(s.owner_ids(), ["owner-1"]);
    assert!(!s.participants["owner-1"].is_connected());
    assert_eq!(s.creator.id, "owner-1");
    assert_eq!(s.creator.kind, OwnerKind::User);
    assert_eq!(s.generation, 1);
    assert_eq!(s.playlist, [] as [PlaylistItem; 0]);
    assert_eq!(
        s.participants.len(),
        1,
        "the creator is the one offline owner"
    );
    assert_eq!(s.action_log, [] as [ActionLogEntry; 0]);
    assert_eq!(s.youtube_iframe, None, "override unset by default");
    assert!(
        !s.permanent,
        "new rooms start temporary until claimed custom"
    );
    assert_eq!(
        s.empty_since,
        Some(from_unix_millis(1_700_000_000_000)),
        "created with no participants: empty from the start"
    );
}

#[test]
fn youtube_iframe_effective_prefers_override() {
    let mut s = sample_state();
    assert!(!s.youtube_iframe_effective(false));
    assert!(s.youtube_iframe_effective(true));
    s.youtube_iframe = Some(true);
    assert!(s.youtube_iframe_effective(false));
    s.youtube_iframe = Some(false);
    assert!(!s.youtube_iframe_effective(true));
}

#[test]
fn action_log_is_bounded_oldest_first() {
    let mut s = sample_state();
    for i in 0..5 {
        s.append_action_log(
            ActionLogEntry::new(&format!("e{i}"), None, from_unix_millis(i)),
            3,
        );
    }
    let actions: Vec<&str> = s.action_log.iter().map(|e| e.action.as_str()).collect();
    assert_eq!(actions, vec!["e2", "e3", "e4"]);
}

#[test]
fn add_remove_participant_leaves_owner_alone() {
    let mut s = sample_state();
    s.add_participant(
        "owner-1",
        Participant::new(Role::Owner, from_unix_millis(10)),
        11,
    );
    assert_eq!(s.empty_since, None, "join clears the empty age");
    s.add_participant(
        "guest-1",
        Participant::new(Role::Guest, from_unix_millis(12)),
        13,
    );
    assert_eq!(s.participants.len(), 2);
    let removed = s.remove_participant("owner-1", 14);
    assert_eq!(removed.map(|p| p.role), Some(Role::Owner));
    assert_eq!(
        s.owner_ids(),
        ["owner-1"],
        "a departed owner keeps the role"
    );
    assert_eq!(s.empty_since, None, "one member left: still not empty");
    assert_eq!(s.remove_participant("nobody", 15), None);
    assert_eq!(s.empty_since, None, "miss changes nothing");
    s.remove_participant("guest-1", 16);
    assert_eq!(
        s.empty_since,
        Some(from_unix_millis(16)),
        "last leave stamps the empty age"
    );
}

#[test]
fn custom_slug_is_permanent_regardless_of_flag() {
    let mut state = sample_state();
    state.permanent = false;
    // A custom slug counts as permanent despite the flag.
    assert!(is_permanent(&state));
    state.room_id = bakawatch_store::repos::rooms::generate_random_slug();
    assert!(
        !is_permanent(&state),
        "random-shaped slugs rely on the flag"
    );
}

#[test]
fn json_round_trip_uses_camel_case_names() {
    let mut s = sample_state();
    s.add_participant(
        "u1",
        Participant {
            role: Role::Moderator,
            username: Some("mo".to_owned()),
            connected_at: from_unix_millis(42),
            presence: PresenceFields::default(),
        },
        43,
    );
    s.append_action_log(
        ActionLogEntry::new("room.created", Some("u1"), from_unix_millis(44)),
        500,
    );
    // Secret material serializes only when present (server-side Valkey
    // JSON); populate it here so the name assertions below hold.
    s.room_security.join_password_enabled = true;
    s.youtube_iframe = Some(true);
    s.room_security.join_password_updated_at = Some(from_unix_millis(45));
    s.room_security.join_password_hash = Some("$argon2id$v=19$test".to_owned());
    s.room_security.join_password_salt = Some("dGVzdA".to_owned());
    s.display_name = Some("Lounge".to_owned());
    s.permanent = true;
    s.empty_since = Some(from_unix_millis(45));

    let json = serde_json::to_string(&s).expect("serialize room state");
    for name in [
        "roomId",
        "creator",
        "playlist",
        "playback",
        "paused",
        "playbackRate",
        "timelineAnchorMs",
        "serverNowMs",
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
        "emptySince",
        "updatedAt",
        "generation",
        "revision",
    ] {
        assert!(json.contains(&format!("\"{name}\"")), "missing {name}");
    }
    assert!(!json.contains("owner_id"), "snake_case leaked");
    assert!(
        !json.contains("ownerId"),
        "owner field is gone from the record"
    );

    let back: RoomState = serde_json::from_str(&json).expect("deserialize room state");
    assert_eq!(back, s);
}
