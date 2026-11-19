//! Room-security mutations over WS (`PLAN.md` §2.3, §2.4).
//!
//! C2S `room:password:set {password}`, `room:password:clear {}`,
//! `room:default-role:set {role}`, `room:youtube-iframe:set {enabled?}`,
//! `room:display-name:set {displayName?}`, and `participant:role:update
//! {userId, role}` are owner-only — except the display name (SYNC-150),
//! which moderators share — (gated in
//! [`crate::realtime::gate`] before this handler runs; the handler re-checks
//! the caller's role below). The handler applies
//! the pure [`crate::realtime::room_security`] mutation, persists the room,
//! and fans out `room:snapshot` plus `room:admission:changed` (built by
//! [`crate::realtime::dispatch::s2c::admission_changed_event`], carrying the
//! post-change `admissionVersion`) to the whole room. Success answers nothing
//! directly — like playback, the sender learns the new state through the
//! fan-out. Bad input nacks `invalid_payload`; unknown rooms nack
//! `room_not_found`; a role target that is not a participant nacks
//! `target_not_in_room`; editing the owner's own entry nacks
//! `cannot_change_owner`.

use serde_json::Value;
use tokio::sync::mpsc;

use super::{
    FanoutEvent, RoomBackend, WsState,
    inbound::{InboundEnvelope, SocketState},
};
use crate::realtime::argon::set_join_password_async;
use crate::realtime::dispatch::router::error_event;
use crate::realtime::dispatch::s2c::admission_changed_event;
use crate::realtime::dispatch::snapshot::build_snapshot_value;
use crate::realtime::state::{Role, RoomState, now_ms};
use crate::realtime::{
    ParticipantRoleError, clear_join_password, set_default_role, set_display_name,
    set_participant_role, set_youtube_iframe,
};

/// `room:error` code when the role target is not a participant.
pub const TARGET_NOT_IN_ROOM_CODE: &str = "target_not_in_room";
/// `room:error` code when the role target is the room owner itself.
pub const CANNOT_CHANGE_OWNER_CODE: &str = "cannot_change_owner";

/// Apply one security op to an in-memory room state. `Err(code)` is the
/// `room:error` code to nack: `invalid_payload` for an unknown message,
/// missing/bad field, empty password, `owner` as the default role, or an
/// unknown role value; `target_not_in_room` for a non-participant role
/// target; `cannot_change_owner` for the owner's own entry. Password hashing
/// runs on the blocking pool; a blocking failure nacks (fail closed).
async fn apply_security_op(
    state: &mut RoomState,
    msg_type: &str,
    payload: &Value,
    now: i64,
) -> Result<(), &'static str> {
    match msg_type {
        "room:password:set" => {
            let password = payload
                .get("password")
                .and_then(Value::as_str)
                .ok_or("invalid_payload")?;
            set_join_password_async(state, password, now)
                .await
                .map_err(|_| "invalid_payload")
        }
        "room:password:clear" => {
            clear_join_password(state, now);
            Ok(())
        }
        "room:default-role:set" => {
            let role: Role = payload
                .get("role")
                .cloned()
                .ok_or("invalid_payload")
                .and_then(|v| serde_json::from_value(v).map_err(|_| "invalid_payload"))?;
            set_default_role(state, role, now).map_err(|_| "invalid_payload")
        }
        "room:youtube-iframe:set" => {
            // `enabled: true/false` pins the room; absent or null clears
            // back to the `YOUTUBE_IFRAME_DEFAULT` server setting.
            let enabled = match payload.get("enabled") {
                None | Some(Value::Null) => None,
                Some(Value::Bool(on)) => Some(*on),
                Some(_) => return Err("invalid_payload"),
            };
            set_youtube_iframe(state, enabled, now);
            Ok(())
        }
        "room:display-name:set" => {
            // Absent or null clears back to the slug; anything non-string
            // is bad input. Length and control-character rules live in
            // `set_display_name` and nack as `invalid_payload` here.
            let name = match payload.get("displayName") {
                None | Some(Value::Null) => None,
                Some(Value::String(s)) => Some(s.as_str()),
                Some(_) => return Err("invalid_payload"),
            };
            set_display_name(state, name, now).map_err(|_| "invalid_payload")
        }
        "participant:role:update" => {
            let target_id = payload
                .get("userId")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or("invalid_payload")?;
            let role: Role = payload
                .get("role")
                .cloned()
                .ok_or("invalid_payload")
                .and_then(|v| serde_json::from_value(v).map_err(|_| "invalid_payload"))?;
            set_participant_role(state, target_id, role, now).map_err(|e| match e {
                ParticipantRoleError::UnknownParticipant => TARGET_NOT_IN_ROOM_CODE,
                ParticipantRoleError::CannotChangeOwner => CANNOT_CHANGE_OWNER_CODE,
            })
        }
        _ => Err("invalid_payload"),
    }
}

/// Fan out the post-change snapshot plus the admission notice. The
/// snapshot carries the effective YouTube IFrame value (resolved against
/// the server default); the admission notice version only moves for
/// admission changes (passwords, default role).
fn publish_security_changed(state: &WsState, room: &str, room_state: &RoomState) {
    state.fanout().publish(FanoutEvent::room(
        room,
        build_snapshot_value(room_state, state.serve_config().youtube_iframe_default),
    ));
    state
        .fanout()
        .publish(FanoutEvent::room(room, admission_changed_event(room_state)));
}

async fn nack(out_tx: &mpsc::Sender<axum::extract::ws::Message>, code: &str) -> bool {
    use axum::extract::ws::Message;
    out_tx
        .try_send(Message::Text(error_event(code, None).to_string().into()))
        .is_ok()
}

/// Run a `room:password:set`, `room:password:clear`,
/// `room:default-role:set`, `room:youtube-iframe:set`,
/// `room:display-name:set`, or `participant:role:update` command: apply,
/// persist, and fan out `room:snapshot` + `room:admission:changed` to the
/// room.
pub async fn handle_room_security(
    state: &WsState,
    out_tx: &mpsc::Sender<axum::extract::ws::Message>,
    sock: &mut SocketState,
    envelope: &InboundEnvelope,
    site_admin: bool,
) -> bool {
    let room = envelope
        .fields
        .get("roomId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| sock.rooms.iter().next().cloned());
    let Some(room) = room else {
        return nack(out_tx, "invalid_payload").await;
    };
    // Defense in depth: the dispatch gate already restricts these ops, but
    // the handler re-checks the caller's room role so a direct call can
    // never mutate. Passwords, the default role, and participant roles stay
    // owner-only; the display name (SYNC-150) admits moderators too.
    // The YouTube iframe setting is also open to site admins (room settings,
    // not room membership); everything else in this handler is owner-only.
    let allowed = match envelope.msg_type.as_str() {
        "room:display-name:set" => matches!(sock.role, Role::Owner | Role::Moderator),
        _ => sock.role == Role::Owner,
    };
    let admin_setting = site_admin && envelope.msg_type == "room:youtube-iframe:set";
    if !allowed && !admin_setting {
        return nack(out_tx, crate::realtime::gate::UNAUTHORIZED_CODE).await;
    }
    let payload = envelope.payload();
    let now = now_ms();
    match state.backend() {
        RoomBackend::Fake(fake) => {
            let mut guard = fake.lock().await;
            let Some(room_state) = guard.rooms.get_mut(&room) else {
                return nack(out_tx, "room_not_found").await;
            };
            if let Err(code) =
                apply_security_op(room_state, &envelope.msg_type, &payload, now).await
            {
                return nack(out_tx, code).await;
            }
            publish_security_changed(state, &room, room_state);
            guard.commit_fake_write(&room);
            true
        }
        RoomBackend::Live(store) => {
            let mut room_state = match store.get_room_state(&room).await {
                Ok(Some(saved)) => saved,
                Ok(None) => return nack(out_tx, "room_not_found").await,
                Err(_) => return nack(out_tx, "internal").await,
            };
            if let Err(code) =
                apply_security_op(&mut room_state, &envelope.msg_type, &payload, now).await
            {
                return nack(out_tx, code).await;
            }
            if store.put_room_state(&room_state).await.is_err() {
                return nack(out_tx, "internal").await;
            }
            publish_security_changed(state, &room, &room_state);
            true
        }
        RoomBackend::Disabled => nack(out_tx, "internal").await,
    }
}

#[cfg(test)]
mod tests;
