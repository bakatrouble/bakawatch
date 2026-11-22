//! Pure room-join decisions, shared by the Valkey path and the in-memory
//! path.
//!
//! Everything here is a function of values: the room state, the caller, the
//! parsed join payload, and the clock. No store, no network, no argon2. The
//! shells ([`store_join`](super::store_join) against Valkey and the
//! in-memory join in [`flow`](super::flow)) do the identity check and the
//! persistence, then call these functions for the decisions and the events.
//! One decision path means the two shells cannot drift.

use serde_json::Value;

use super::join::{JoinPayload, JoinReject, capabilities_event, check_password, control_event};
use super::snapshot::build_snapshot_value;
use bakasync_domain::caller::Caller;
use bakasync_domain::state::{Participant, Role, RoomState, add_participant};

/// Display name for a joining participant. An explicit username wins. A guest
/// with none keeps the name it already has in this room, otherwise gets a
/// random petname (same generator as room slugs). Accounts without a
/// username get none.
#[must_use]
pub fn join_username(
    state: &RoomState,
    caller: &Caller,
    requested: Option<&str>,
) -> Option<String> {
    if let Some(name) = requested {
        return Some(name.to_owned());
    }
    match caller {
        Caller::Anonymous { user_id, .. } => state
            .participants
            .get(user_id)
            .and_then(|existing| existing.username.clone())
            .or_else(|| Some(bakasync_domain::slugs::generate_random_slug())),
        Caller::Account { .. } => None,
    }
}

/// Gate on the room password, pick the role, and add the participant.
///
/// Called with the room already loaded and the identity already verified.
/// On `Err` the state is untouched: the password gate runs before any
/// mutation. Returns the role the caller joins with.
///
/// # Errors
///
/// The password reason from [`check_password`]. The room is left unchanged.
pub fn apply_join(
    state: &mut RoomState,
    caller: &Caller,
    payload: &JoinPayload,
    now_ms: i64,
) -> Result<Role, JoinReject> {
    check_password(state, payload.join_password.as_deref())?;
    let role = if caller.user_id() == state.owner_id {
        Role::Owner
    } else {
        state.room_security.default_join_role
    };
    let mut participant = Participant::new(role, now_ms);
    participant.username = join_username(state, caller, payload.username.as_deref());
    payload
        .avatar_style
        .clone_into(&mut participant.avatar_style);
    add_participant(state, caller.user_id(), participant, now_ms);
    Ok(role)
}

/// The three S2C events a successful join answers with: the snapshot, the
/// caller's capabilities, and the room control state.
#[must_use]
pub fn join_events(
    state: &RoomState,
    room_id: &str,
    caller: &Caller,
    role: Role,
    youtube_iframe_default: bool,
) -> Vec<Value> {
    vec![
        build_snapshot_value(state, youtube_iframe_default),
        capabilities_event(room_id, caller.user_id(), role),
        control_event(state),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use bakasync_domain::state::{OwnerKind, create_room_state};

    fn anon(user_id: &str) -> Caller {
        Caller::Anonymous {
            user_id: user_id.to_owned(),
            user_secret: "secret".to_owned(),
        }
    }

    fn payload(username: Option<&str>, password: Option<&str>) -> JoinPayload {
        JoinPayload {
            room_id: None,
            username: username.map(str::to_owned),
            avatar_style: None,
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
        assert!(bakasync_domain::slugs::is_valid_slug(&name), "{name}");
        assert!(name.chars().count() <= 64);
    }

    #[test]
    fn guest_rejoin_keeps_existing_name() {
        let mut state = create_room_state("r", "owner", OwnerKind::Anonymous, 0);
        let mut participant = Participant::new(Role::Guest, 0);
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
            site_role: bakasync_domain::caller::SiteRole::User,
        };
        assert_eq!(join_username(&state, &caller, None), None);
    }

    #[test]
    fn owner_joins_as_owner_and_is_added_once() {
        let mut state = create_room_state("r", "owner", OwnerKind::Anonymous, 0);
        let role =
            apply_join(&mut state, &anon("owner"), &payload(None, None), 5).expect("owner joins");
        assert_eq!(role, Role::Owner);
        assert!(state.participants.contains_key("owner"));
    }

    #[test]
    fn guest_gets_the_room_default_role() {
        let mut state = create_room_state("r", "owner", OwnerKind::Anonymous, 0);
        let role = apply_join(&mut state, &anon("guest"), &payload(Some("mo"), None), 5)
            .expect("guest joins");
        assert_eq!(role, state.room_security.default_join_role);
        assert_eq!(state.participants["guest"].username.as_deref(), Some("mo"));
    }

    #[test]
    fn guest_without_name_gets_a_petname_on_the_live_and_fake_paths_alike() {
        // One decision path: a nameless guest always gets a generated name.
        let mut state = create_room_state("r", "owner", OwnerKind::Anonymous, 0);
        apply_join(&mut state, &anon("guest"), &payload(None, None), 5).expect("guest joins");
        let name = state.participants["guest"]
            .username
            .clone()
            .expect("generated name");
        assert!(bakasync_domain::slugs::is_valid_slug(&name), "{name}");
    }

    #[test]
    fn password_gate_leaves_the_room_unchanged() {
        let mut state = create_room_state("r", "owner", OwnerKind::Anonymous, 0);
        bakasync_domain::room_security::set_join_password(&mut state, "pw", 0)
            .expect("set password");
        let before = state.clone();
        let result = apply_join(&mut state, &anon("guest"), &payload(None, Some("nope")), 5);
        assert!(result.is_err());
        assert_eq!(state, before);
    }
}
