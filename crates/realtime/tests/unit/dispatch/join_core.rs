use bakawatch_realtime::dispatch::join::{JoinPayload, JoinReject, PasswordCheck};
use bakawatch_realtime::dispatch::join_core::*;
use bakawatch_schema::instant::from_unix_millis;
use bakawatch_schema::room::Caller;
use bakawatch_schema::room::OwnerKind;
use bakawatch_schema::room::Participant;
use bakawatch_schema::room::Role;
use bakawatch_schema::room::create_room_state;

fn anon(user_id: &str) -> Caller {
    Caller::Anonymous {
        user_id: user_id.to_owned(),
        user_secret: "secret".to_owned(),
    }
}

/// A verdict that admits the caller against a room with no password.
fn open() -> PasswordCheck {
    PasswordCheck {
        hash: None,
        verdict: Ok(()),
    }
}

fn payload(username: Option<&str>, password: Option<&str>) -> JoinPayload {
    JoinPayload {
        room_id: None,
        username: username.map(str::to_owned),
        join_password: password.map(str::to_owned),
        ..JoinPayload::default()
    }
}

#[test]
fn explicit_username_is_kept() {
    let state = create_room_state("r", "owner", OwnerKind::Anonymous, 0);
    assert_eq!(
        join_username(&state, &anon("u1"), Some("mo")).as_deref(),
        Some("mo")
    );
}

#[test]
fn guest_without_name_gets_petname_slug_shape() {
    let state = create_room_state("r", "owner", OwnerKind::Anonymous, 0);
    let name = join_username(&state, &anon("u1"), None).expect("guest name");
    assert!(bakawatch_store::slugs::is_valid_slug(&name), "{name}");
    assert!(name.chars().count() <= 64);
}

#[test]
fn guest_rejoin_keeps_existing_name() {
    let mut state = create_room_state("r", "owner", OwnerKind::Anonymous, 0);
    let mut participant = Participant::new(Role::Guest, from_unix_millis(0));
    participant.username = Some("kind-brave-otter".to_owned());
    state.participants.insert("u1".to_owned(), participant);
    assert_eq!(
        join_username(&state, &anon("u1"), None).as_deref(),
        Some("kind-brave-otter")
    );
}

#[test]
fn account_without_name_gets_none() {
    let state = create_room_state("r", "owner", OwnerKind::Anonymous, 0);
    let caller = Caller::Account {
        user_id: "acc".to_owned(),
        site_role: bakawatch_schema::room::caller::SiteRole::User,
    };
    assert_eq!(join_username(&state, &caller, None), None);
}

#[test]
fn owner_joins_as_owner_and_is_added_once() {
    let mut state = create_room_state("r", "owner", OwnerKind::Anonymous, 0);
    let role = apply_join(&mut state, &anon("owner"), &payload(None, None), &open(), 5)
        .expect("owner joins");
    assert_eq!(role, Role::Owner);
    assert!(state.participants.contains_key("owner"));
}

#[test]
fn guest_gets_the_room_default_role() {
    let mut state = create_room_state("r", "owner", OwnerKind::Anonymous, 0);
    let role = apply_join(
        &mut state,
        &anon("guest"),
        &payload(Some("mo"), None),
        &open(),
        5,
    )
    .expect("guest joins");
    assert_eq!(role, state.room_security.default_join_role);
    assert_eq!(state.participants["guest"].username.as_deref(), Some("mo"));
}

#[test]
fn guest_without_name_gets_a_petname_on_the_live_and_fake_paths_alike() {
    // One decision path: a nameless guest always gets a generated name.
    let mut state = create_room_state("r", "owner", OwnerKind::Anonymous, 0);
    apply_join(&mut state, &anon("guest"), &payload(None, None), &open(), 5).expect("guest joins");
    let name = state.participants["guest"]
        .username
        .clone()
        .expect("generated name");
    assert!(bakawatch_store::slugs::is_valid_slug(&name), "{name}");
}

#[test]
fn password_gate_leaves_the_room_unchanged() {
    let mut state = create_room_state("r", "owner", OwnerKind::Anonymous, 0);
    bakawatch_realtime::identity::argon::set_join_password(&mut state, "pw", 0)
        .expect("set password");
    let before = state.clone();
    let rejected = PasswordCheck {
        hash: state.room_security.join_password_hash.clone(),
        verdict: Err(JoinReject::InvalidPassword),
    };
    let result = apply_join(
        &mut state,
        &anon("guest"),
        &payload(None, Some("nope")),
        &rejected,
        5,
    );
    assert_eq!(result, Err(JoinReject::InvalidPassword));
    assert_eq!(state, before);
}

#[test]
fn verdict_for_a_replaced_password_is_refused() {
    // Checked against no password; the room has since got one.
    let mut state = create_room_state("r", "owner", OwnerKind::Anonymous, 0);
    bakawatch_realtime::identity::argon::set_join_password(&mut state, "new", 0)
        .expect("set password");
    let unchecked = PasswordCheck {
        hash: None,
        verdict: Ok(()),
    };
    let before = state.clone();
    let result = apply_join(
        &mut state,
        &anon("guest"),
        &payload(None, Some("old")),
        &unchecked,
        5,
    );
    assert_eq!(result, Err(JoinReject::InvalidPassword));
    assert_eq!(state, before);
}
