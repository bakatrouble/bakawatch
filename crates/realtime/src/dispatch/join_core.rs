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
use crate::room::state::add_participant;
use bakawatch_schema::room::caller::Caller;
use bakawatch_schema::room::{Participant, Role, RoomState};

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
            .or_else(|| Some(bakawatch_store::slugs::generate_random_slug())),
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
