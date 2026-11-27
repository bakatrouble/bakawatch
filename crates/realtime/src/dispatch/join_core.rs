//! Pure room-join decisions used by the store-backed join flow.
//!
//! Everything here is a function of values: the room state, the caller, the
//! parsed join payload, and the clock. No store, no network, no argon2. The
//! shell ([`store_join`](super::store_join), against the store) does the
//! identity check and the persistence, then calls these functions for the
//! decisions and the events, so production and tests share one decision path.

use bakawatch_schema::instant::from_unix_millis;

use super::join::{JoinPayload, JoinReject, PasswordCheck, capabilities_event, control_event};
use super::snapshot::build_snapshot_message;
use bakawatch_schema::room::caller::Caller;
use bakawatch_schema::room::{Participant, Role, RoomState};
use bakawatch_schema::ws::ServerMessage;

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
            .or_else(|| Some(bakawatch_store::repos::rooms::generate_random_slug())),
        Caller::Account { .. } => None,
    }
}

/// Gate on the password verdict, pick the role, and add the participant.
///
/// Called with the room already loaded, the identity already verified, and
/// the password already checked off-thread (see
/// [`check_password`](super::join::check_password)). A verdict reached
/// against a different stored hash is refused. On `Err` the state is
/// untouched. Returns the role the caller joins with.
///
/// # Errors
///
/// The password reason in the verdict, or `InvalidPassword` when the stored
/// hash changed since the check. The room is left unchanged.
pub fn apply_join(
    state: &mut RoomState,
    caller: &Caller,
    payload: &JoinPayload,
    password: &PasswordCheck,
    now_ms: i64,
) -> Result<Role, JoinReject> {
    if state.room_security.join_password_hash != password.hash {
        return Err(JoinReject::InvalidPassword);
    }
    password.verdict?;
    // A user who still holds a durable owner or moderator role joins with it;
    // everyone else joins with the room's default role.
    let role = match state.participants.get(caller.user_id()) {
        Some(entry) if entry.role != Role::Guest => entry.role,
        _ => state.room_security.default_join_role,
    };
    let mut participant = Participant::new(role, from_unix_millis(now_ms));
    participant.username = join_username(state, caller, payload.username.as_deref());
    state.add_participant(caller.user_id(), participant, now_ms);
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
) -> Vec<ServerMessage> {
    vec![
        build_snapshot_message(state, youtube_iframe_default),
        capabilities_event(room_id, caller.user_id(), role),
        control_event(state),
    ]
}
