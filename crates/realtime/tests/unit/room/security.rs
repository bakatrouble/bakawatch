use bakawatch_schema::instant::from_unix_millis;
use bakawatch_schema::room::OwnerKind;
use bakawatch_schema::room::Role;
use bakawatch_schema::room::RoomState;
use bakawatch_schema::room::create_room_state;
use bakawatch_schema::room::rules::security::*;
use bakawatch_schema::shared::room::security::RoomSecurityPublic;

fn sample_state() -> RoomState {
    create_room_state("room-1", "owner-1", OwnerKind::User, 1_700_000_000_000)
}

fn set_test_password(s: &mut RoomState, now_ms: i64) {
    apply_join_password(
        s,
        "$argon2id$v=19$m=19456,t=2,p=1$c2FsdA$aGFzaA".to_owned(),
        Some("c2FsdA".to_owned()),
        now_ms,
    );
}

#[test]
fn clear_disables_password_and_drops_secrets() {
    let mut s = sample_state();
    set_test_password(&mut s, 100);
    clear_join_password(&mut s, 200);
    assert!(!s.room_security.join_password_enabled);
    assert_eq!(s.room_security.join_password_hash, None);
    assert_eq!(s.room_security.join_password_salt, None);
}

#[test]
fn youtube_iframe_set_and_clear() {
    let mut s = sample_state();
    assert_eq!(s.youtube_iframe, None);
    set_youtube_iframe(&mut s, Some(true), 100);
    assert_eq!(s.youtube_iframe, Some(true));
    assert_eq!(s.updated_at, from_unix_millis(100));
    set_youtube_iframe(&mut s, Some(false), 200);
    assert_eq!(s.youtube_iframe, Some(false));
    set_youtube_iframe(&mut s, None, 300);
    assert_eq!(s.youtube_iframe, None);
    assert_eq!(s.updated_at, from_unix_millis(300));
}

#[test]
fn youtube_iframe_leaves_admission_alone() {
    let mut s = sample_state();
    let version = s.room_security.admission_version;
    set_youtube_iframe(&mut s, Some(true), 100);
    assert_eq!(s.room_security.admission_version, version);
}

#[test]
fn public_view_contains_no_hash_or_salt() {
    let mut s = sample_state();
    set_test_password(&mut s, 100);
    let public = RoomSecurityPublic::from(&s);
    let json = serde_json::to_string(&public).expect("serialize projection");
    for name in [
        "joinPasswordEnabled",
        "joinPasswordUpdatedAt",
        "admissionVersion",
        "defaultJoinRole",
    ] {
        assert!(json.contains(&format!("\"{name}\"")), "missing {name}");
    }
    for leaked in ["hash", "salt", "Hash", "Salt"] {
        assert!(!json.contains(leaked), "secret leaked: {leaked}");
    }
    // ... while the full server-side record does carry the secrets.
    let full = serde_json::to_string(&s.room_security).expect("serialize full");
    assert!(full.contains("joinPasswordHash"));
    assert!(full.contains("joinPasswordSalt"));
}

#[test]
fn default_role_accepts_guest_and_moderator_but_rejects_owner() {
    let mut s = sample_state();
    assert_eq!(s.room_security.default_join_role, Role::Guest);
    set_default_role(&mut s, Role::Moderator, 100).expect("moderator ok");
    assert_eq!(s.room_security.default_join_role, Role::Moderator);
    set_default_role(&mut s, Role::Guest, 101).expect("guest ok");
    assert_eq!(s.room_security.default_join_role, Role::Guest);
    assert_eq!(
        set_default_role(&mut s, Role::Owner, 102),
        Err(RoomSecurityError::InvalidDefaultRole)
    );
    assert_eq!(s.room_security.default_join_role, Role::Guest);
}

#[test]
fn admission_version_increments_on_every_change() {
    let mut s = sample_state();
    let v0 = s.room_security.admission_version;
    set_test_password(&mut s, 100);
    assert_eq!(s.room_security.admission_version, v0 + 1);
    set_default_role(&mut s, Role::Moderator, 101).expect("role");
    assert_eq!(s.room_security.admission_version, v0 + 2);
    clear_join_password(&mut s, 102);
    assert_eq!(s.room_security.admission_version, v0 + 3);
}

#[test]
fn join_password_updated_at_changes_on_set_and_clear() {
    let mut s = sample_state();
    assert_eq!(s.room_security.join_password_updated_at, None);
    set_test_password(&mut s, 100);
    assert_eq!(
        s.room_security.join_password_updated_at,
        Some(from_unix_millis(100))
    );
    set_test_password(&mut s, 200);
    assert_eq!(
        s.room_security.join_password_updated_at,
        Some(from_unix_millis(200))
    );
    clear_join_password(&mut s, 300);
    assert_eq!(
        s.room_security.join_password_updated_at,
        Some(from_unix_millis(300))
    );
}

#[test]
fn participant_role_update_guest_to_moderator() {
    use bakawatch_schema::room::Participant;
    use bakawatch_schema::room::rules::state::add_participant;
    let mut s = sample_state();
    add_participant(
        &mut s,
        "owner-1",
        Participant::new(Role::Owner, from_unix_millis(10)),
        11,
    );
    add_participant(
        &mut s,
        "guest-1",
        Participant::new(Role::Guest, from_unix_millis(12)),
        13,
    );
    set_participant_role(&mut s, "guest-1", Role::Moderator, 200).expect("promote");
    assert_eq!(s.participants["guest-1"].role, Role::Moderator);
    assert_eq!(s.updated_at, from_unix_millis(200));
    assert_eq!(s.owner_id, "owner-1", "owner fields untouched");
    set_participant_role(&mut s, "guest-1", Role::Guest, 201).expect("demote");
    assert_eq!(s.participants["guest-1"].role, Role::Guest);
}

#[test]
fn participant_role_update_rejects_owner_self_demotion() {
    use bakawatch_schema::room::Participant;
    use bakawatch_schema::room::rules::state::add_participant;
    let mut s = sample_state();
    add_participant(
        &mut s,
        "owner-1",
        Participant::new(Role::Owner, from_unix_millis(10)),
        11,
    );
    assert_eq!(
        set_participant_role(&mut s, "owner-1", Role::Guest, 200),
        Err(ParticipantRoleError::CannotChangeOwner)
    );
    assert_eq!(s.participants["owner-1"].role, Role::Owner);
}

#[test]
fn participant_role_update_rejects_unknown_participant() {
    use bakawatch_schema::room::Participant;
    use bakawatch_schema::room::rules::state::add_participant;
    let mut s = sample_state();
    add_participant(
        &mut s,
        "owner-1",
        Participant::new(Role::Owner, from_unix_millis(10)),
        11,
    );
    assert_eq!(
        set_participant_role(&mut s, "nobody", Role::Moderator, 200),
        Err(ParticipantRoleError::UnknownParticipant)
    );
}
