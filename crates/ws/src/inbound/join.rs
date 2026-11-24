use serde_json::Value;
use tokio::sync::mpsc;

use super::super::{FanoutEvent, WsState};
use super::{SocketState, send_values};
use bakawatch_realtime::dispatch::join::join_display_fields_valid;
use bakawatch_realtime::dispatch::router::error_event;
use bakawatch_realtime::dispatch::s2c::room_deleted_event;
use bakawatch_realtime::dispatch::{parse_join_payload, resolve_caller};
use bakawatch_realtime::room::gate::{self, UNAUTHORIZED_CODE};
use bakawatch_realtime::room::lifecycle::delete::delete_room;
use bakawatch_realtime::room::state::now_ms;
use bakawatch_schema::room::Role;
use bakawatch_schema::shared::{RoomControlMessage, RoomSnapshotMessage};
use bakawatch_schema::shared::{RoomDeleteMessage, RoomJoinMessage};
use bakawatch_schema::shared::{RoomJoinRejectedMessage, SessionCapabilitiesMessage};

// Run `room:delete` from the owner only (T25): confirm check, store
// deletion, `room:deleted` fan-out to every socket in the room (the
// transport then closes them), and registry cleanup.
//
/// @channel /api/ws
/// Delete a room over the socket.
/// Owner or admin only; fans out room:deleted before the room goes away.
/// @tag room
/// @send RoomDelete: $RoomDeleteMessage
/// @openapi message RoomDelete
/// name: room:delete
pub(crate) async fn handle_room_delete(
    state: &WsState,
    out_tx: &mpsc::Sender<axum::extract::ws::Message>,
    sock: &mut SocketState,
    msg: &RoomDeleteMessage,
) -> bool {
    let room = msg
        .envelope
        .room_slug()
        .or_else(|| sock.rooms.iter().next().cloned());
    let Some(room) = room else {
        return send_values(out_tx, &[error_event("invalid_payload", None)]).await;
    };
    if !gate::authorize(sock.session_kind, sock.role, "room:delete") {
        return send_values(out_tx, &[error_event(UNAUTHORIZED_CODE, None)]).await;
    }
    let confirm = msg.confirm.as_deref().unwrap_or_default();
    let store = state.store();
    let saved = match store.live.get_state(&room).await {
        Ok(Some(saved)) => saved,
        Ok(None) => return send_values(out_tx, &[error_event("room_not_found", None)]).await,
        Err(_) => return send_values(out_tx, &[error_event("internal", None)]).await,
    };
    if !bakawatch_realtime::room::lifecycle::delete::confirm_matches(&saved, confirm) {
        return send_values(out_tx, &[error_event("confirm_mismatch", None)]).await;
    }
    let Some(actor) = sock.caller.clone() else {
        return send_values(out_tx, &[error_event("internal", None)]).await;
    };
    let outcome = delete_room(store, &room, &actor).await;
    match outcome {
        Ok(_) => {
            state
                .fanout()
                .publish(FanoutEvent::room(&room, room_deleted_event(&room)));
            state.registry().remove_room(&room).await;
            tracing::info!(
                room = %bakawatch_telemetry::redact::redact("roomId", &room),
                "room deleted"
            );
            true
        }
        Err(err) => send_values(out_tx, &[error_event(err.code(), None)]).await,
    }
}

/// The backend's direct join reply, split into its typed parts: the room
/// snapshot (carries the joined room id), the optional room control fan-out,
/// and everything answered directly on the joining socket.
struct JoinReply {
    room_id: Option<String>,
    control: Option<Value>,
    direct: Vec<Value>,
}

/// Split the triple: snapshot + capabilities answer the sender directly,
/// `room:control` is fanned out so the whole room sees the new member.
/// Events are classified through their typed S2C structs.
fn split_join_events(events: &[Value]) -> JoinReply {
    let mut direct = Vec::with_capacity(events.len());
    let mut room_id: Option<String> = None;
    let mut control: Option<Value> = None;
    for event in events {
        if let Ok(snapshot) = serde_json::from_value::<RoomSnapshotMessage>(event.clone())
            && snapshot.msg_type == "room:snapshot"
        {
            room_id = Some(snapshot.room_id);
            direct.push(event.clone());
        } else if let Ok(control_msg) = serde_json::from_value::<RoomControlMessage>(event.clone())
            && control_msg.msg_type == "room:control"
        {
            control = Some(event.clone());
        } else {
            direct.push(event.clone());
        }
    }
    JoinReply {
        room_id,
        control,
        direct,
    }
}

// Run `room:join`: resolve the account caller, run the backend flow, send
// the direct replies, register membership, and fan out `room:control`.
//
/// @channel /api/ws
/// Join a room.
/// Authenticates as owner, member, or guest; answers with room:snapshot
/// or room:join:rejected.
/// @tag room
/// @send RoomJoin: $RoomJoinMessage
/// @openapi message RoomJoin
/// name: room:join
pub(crate) async fn handle_join(
    state: &WsState,
    out_tx: &mpsc::Sender<axum::extract::ws::Message>,
    sock: &mut SocketState,
    session: Option<&tower_sessions::Session>,
    msg: &RoomJoinMessage,
) -> bool {
    let account_session = state.account_session(session).await;
    let account = account_session.as_ref().map(|a| a.caller.clone());
    // The message already parsed once into its typed struct at the
    // transport; a shape violation nacks `invalid_payload` there. Only
    // overlong display fields use the `invalid_payload` path below — every
    // other rejection follows the `room:join:rejected` flow.
    let mut msg = msg.clone();
    // Accounts join under their display name (else the username): an
    // explicit `username` still wins, anonymous petnames are untouched.
    if msg.username.is_none()
        && let Some(account) = &account_session
        && !account.presence_name.trim().is_empty()
    {
        msg.username = Some(account.presence_name.clone());
    }
    if !join_display_fields_valid(msg.username.as_deref()) {
        return send_values(out_tx, &[error_event("invalid_payload", None)]).await;
    }
    // The backend decodes its `JoinPayload` from this value; unknown fields
    // (the `type` tag, the envelope meta) are ignored there.
    let payload = serde_json::to_value(&msg).unwrap_or(Value::Null);
    let events = state
        .backend()
        .handle_join(&payload, account.clone(), state.serve_config(), now_ms())
        .await;
    let mut reply = split_join_events(&events);
    // L01: mint the viewer capability for the joining identity and attach
    // it to the direct `session:capabilities` event.
    if let Some(room) = reply.room_id.as_deref() {
        let join_user = account
            .as_ref()
            .map(|caller| caller.user_id().to_owned())
            .or_else(|| msg.user_id.clone());
        if let Some(user) = join_user {
            bakawatch_realtime::hub::local_media::attach_viewer_token(
                state.hub(),
                room,
                &user,
                &mut reply.direct,
            )
            .await;
        }
    }
    if !send_values(out_tx, &reply.direct).await {
        return false;
    }
    let Some(room) = reply.room_id else {
        // Join rejected: the direct reply already carries the reason.
        if let Some(reason) = reply.direct.iter().find_map(|event| {
            serde_json::from_value::<RoomJoinRejectedMessage>(event.clone())
                .ok()
                .filter(|rejected| rejected.msg_type == "room:join:rejected")
                .map(|rejected| rejected.payload.reason)
        }) {
            tracing::debug!(outcome = "rejected", reason = %reason, "room join");
        }
        return true;
    };
    // Remember the gate context for later mutations: the joined surface and
    // the identity's room role from `session:capabilities`. The surface
    // comes from the decoded struct; the role from the direct reply.
    sock.session_kind = msg.session_kind;
    sock.role = reply
        .direct
        .iter()
        .filter_map(|event| {
            serde_json::from_value::<SessionCapabilitiesMessage>(event.clone()).ok()
        })
        .find(|capabilities| capabilities.msg_type == "session:capabilities")
        .map_or(Role::Guest, |capabilities| capabilities.payload.role);
    sock.user_id = account
        .as_ref()
        .map(|caller| caller.user_id().to_owned())
        .or_else(|| msg.user_id.clone());
    // Remember the proven caller for `room:delete` (T25): the session
    // account when present, else the anonymous pair from this payload.
    if let Ok(parsed) = parse_join_payload(&payload) {
        sock.caller = resolve_caller(&parsed, account.clone()).ok();
    }
    sock.rooms.insert(room.clone());
    state
        .registry()
        .join(&room, sock.id, sock.user_id.as_deref())
        .await;
    tracing::debug!(
        outcome = "joined",
        room = %bakawatch_telemetry::redact::redact("roomId", &room),
        session_kind = ?sock.session_kind,
        role = ?sock.role,
        "room join"
    );
    bakawatch_realtime::hub::ticker::ensure_started(&room, state.hub().clone());
    if let Some(control) = reply.control {
        state.fanout().publish(FanoutEvent::room(&room, control));
    }
    true
}
