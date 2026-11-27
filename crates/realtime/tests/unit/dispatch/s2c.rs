use bakawatch_realtime::dispatch::s2c::*;
use bakawatch_realtime::identity::argon::set_join_password;
use bakawatch_schema::instant::from_unix_millis;
use bakawatch_schema::room::OwnerKind;
use bakawatch_schema::room::Role;
use bakawatch_schema::room::RoomState;
use bakawatch_schema::room::create_room_state;
use bakawatch_schema::ws::ServerMessage;

fn sample_state() -> RoomState {
    create_room_state("room-1", "owner-1", OwnerKind::User, 100)
}

#[test]
fn admission_changed_carries_public_view_only() {
    let mut state = sample_state();
    set_join_password(&mut state, "s3cret-password", 200).expect("set password");
    let event = admission_changed_event(&state);
    assert_eq!(event.message_type(), "room:admission:changed");
    let ServerMessage::AdmissionChanged(notice) = event else {
        panic!("expected room:admission:changed");
    };
    assert_eq!(notice.payload.security.admission_version, 2);
    assert!(notice.payload.security.join_password_enabled);
    let text = ServerMessage::AdmissionChanged(notice).into_text();
    assert!(!text.contains("joinPasswordHash"), "hash leaked");
    assert!(!text.contains("joinPasswordSalt"), "salt leaked");
}

#[test]
fn capabilities_token_optional() {
    let bare = capabilities_event_full("r", "u", Role::Guest, None);
    let ServerMessage::SessionCapabilities(bare) = bare else {
        panic!("expected session:capabilities");
    };
    assert!(bare.payload.viewer_token.is_none());
    assert!(!bare.payload.can_mutate);
    let tokened = capabilities_event_full("r", "u", Role::Owner, Some("vt-1"));
    let ServerMessage::SessionCapabilities(tokened) = tokened else {
        panic!("expected session:capabilities");
    };
    assert_eq!(tokened.payload.viewer_token.as_deref(), Some("vt-1"));
    assert!(tokened.payload.can_mutate);
}

#[test]
fn deleted_event_shape() {
    let event = room_deleted_event("room-9");
    assert_eq!(event.message_type(), "room:deleted");
    assert_eq!(event.room_id(), Some("room-9"));
    let ServerMessage::RoomDeleted(notice) = event else {
        panic!("expected room:deleted");
    };
    assert_eq!(notice.payload.room_id, "room-9");
}

#[test]
fn presence_entries_keep_join_order() {
    use bakawatch_realtime::room::state::add_participant;
    use bakawatch_schema::room::Participant;
    let mut state = sample_state();
    add_participant(
        &mut state,
        "u-late",
        Participant::new(Role::Guest, from_unix_millis(30)),
        30,
    );
    add_participant(
        &mut state,
        "u-early",
        Participant::new(Role::Guest, from_unix_millis(10)),
        10,
    );
    add_participant(
        &mut state,
        "u-mid",
        Participant::new(Role::Guest, from_unix_millis(20)),
        20,
    );
    let entries = presence_entries(&state);
    let ids: Vec<String> = entries.iter().map(|e| e.user_id.clone()).collect();
    assert_eq!(ids, ["u-early", "u-mid", "u-late"]);
}

#[test]
fn presence_entries_list_participants() {
    use bakawatch_realtime::room::state::add_participant;
    use bakawatch_schema::room::Participant;
    let mut state = sample_state();
    add_participant(
        &mut state,
        "u1",
        Participant::new(Role::Guest, from_unix_millis(10)),
        10,
    );
    let entries = presence_entries(&state);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].user_id, "u1");
    assert_eq!(entries[0].role, Role::Guest);
}
