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
use bakawatch_schema::room::caller::Caller;
use bakawatch_schema::shared::{RoomControlMessage, RoomSnapshotMessage};
use bakawatch_schema::shared::{RoomDeleteMessage, RoomJoinMessage};
use bakawatch_schema::shared::{RoomJoinRejectedMessage, SessionCapabilitiesMessage};

// Run `room:delete` from the owner only (T25): confirm check, store
// deletion, `room:deleted` fan-out to every socket in the room (the
// transport then closes them), and registry cleanup.
//
/// @channel /api/ws
/// Delete a room over the socket.
/// The socket path is owner-only (a site admin who is not the owner cannot
/// delete over it; admin deletion is `DELETE /api/rooms/{id}`). The record is
/// deleted first, then `room:deleted` is fanned out and the transport closes
/// the room's sockets.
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
    let Some(room) = delete_target_room(sock, msg) else {
        return send_values(out_tx, &[error_event("invalid_payload", None)]).await;
    };
    if !gate::authorize(sock.session_kind, sock.role, "room:delete") {
        return send_values(out_tx, &[error_event(UNAUTHORIZED_CODE, None)]).await;
    }
    let confirm = msg.confirm.as_deref().unwrap_or_default();
    let actor = match authorize_delete(state, sock, &room, confirm).await {
        Ok(actor) => actor,
        Err(code) => return send_values(out_tx, &[error_event(code, None)]).await,
    };
    match delete_and_announce(state, &room, &actor).await {
        Ok(()) => true,
        Err(code) => send_values(out_tx, &[error_event(code, None)]).await,
    }
}

/// Delete the room, announce `room:deleted`, and drop its registry entry.
/// The `Err` value is the nack code of a failed deletion.
async fn delete_and_announce(
    state: &WsState,
    room: &str,
    actor: &Caller,
) -> Result<(), &'static str> {
    match delete_room(state.store(), room, actor).await {
        Ok(_) => {
            state
                .fanout()
                .publish(FanoutEvent::room(room, room_deleted_event(room)));
            state.registry().remove_room(room).await;
            tracing::info!(
                room = %bakawatch_telemetry::redact::redact("roomId", room),
                "room deleted"
            );
            Ok(())
        }
        Err(err) => Err(err.code()),
    }
}

/// The target room of a delete: the envelope slug, else the first joined room.
fn delete_target_room(sock: &SocketState, msg: &RoomDeleteMessage) -> Option<String> {
    msg.envelope
        .room_slug()
        .or_else(|| sock.rooms.iter().next().cloned())
}

/// Check the delete preconditions in wire order and return the proven caller.
/// The `Err` value is the nack code for the first failure.
async fn authorize_delete(
    state: &WsState,
    sock: &SocketState,
    room: &str,
    confirm: &str,
) -> Result<Caller, &'static str> {
    let store = state.store();
    let saved = match store.live.get_state(room).await {
        Ok(Some(saved)) => saved,
        Ok(None) => return Err("room_not_found"),
        Err(_) => return Err("internal"),
    };
    if !bakawatch_realtime::room::lifecycle::delete::confirm_matches(&saved, confirm) {
        return Err("confirm_mismatch");
    }
    sock.caller.clone().ok_or("internal")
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
    let JoinRequest { account, msg } = prepare_join(state, session, msg).await;
    // The message already parsed once into its typed struct at the
    // transport; a shape violation nacks `invalid_payload` there. Only
    // overlong display fields use the `invalid_payload` path below — every
    // other rejection follows the `room:join:rejected` flow.
    if !join_display_fields_valid(msg.username.as_deref()) {
        return send_values(out_tx, &[error_event("invalid_payload", None)]).await;
    }
    // The backend decodes its `JoinPayload` from this value; unknown fields
    // (the `type` tag, the envelope meta) are ignored there.
    let payload = serde_json::to_value(&msg).unwrap_or(Value::Null);
    let events = state
        .backend()
        .handle_join(
            &payload,
            account.clone(),
            state.router().limits(),
            state.serve_config(),
            now_ms(),
        )
        .await;
    let mut reply = split_join_events(&events);
    attach_viewer_token(state, account.as_ref(), &msg, &mut reply).await;
    if !send_values(out_tx, &reply.direct).await {
        return false;
    }
    let Some(room) = reply.room_id else {
        // Join rejected: the direct reply already carries the reason.
        log_join_rejection(&reply.direct);
        return true;
    };
    record_join_identity(sock, &msg, account.as_ref(), &reply.direct, &payload);
    announce_join(state, sock, &room, reply.control).await;
    true
}

/// The account this socket joins as, plus the message with its display name
/// filled in from that account.
struct JoinRequest {
    account: Option<Caller>,
    msg: RoomJoinMessage,
}

async fn prepare_join(
    state: &WsState,
    session: Option<&tower_sessions::Session>,
    msg: &RoomJoinMessage,
) -> JoinRequest {
    let account_session = state.account_session(session).await;
    let account = account_session.as_ref().map(|a| a.caller.clone());
    let mut msg = msg.clone();
    fill_account_name(
        &mut msg,
        account_session.as_ref().map(|a| a.presence_name.as_str()),
    );
    JoinRequest { account, msg }
}

/// Register the joined socket, start the room ticker, and fan out
/// `room:control` so the whole room sees the new member.
async fn announce_join(
    state: &WsState,
    sock: &mut SocketState,
    room: &str,
    control: Option<Value>,
) {
    sock.rooms.insert(room.to_owned());
    state
        .registry()
        .join(room, sock.id, sock.user_id.as_deref())
        .await;
    tracing::debug!(
        outcome = "joined",
        room = %bakawatch_telemetry::redact::redact("roomId", room),
        session_kind = ?sock.session_kind,
        role = ?sock.role,
        "room join"
    );
    bakawatch_realtime::hub::ticker::ensure_started(room, state.hub().clone());
    if let Some(control) = control {
        state.fanout().publish(FanoutEvent::room(room, control));
    }
}

/// Accounts join under their display name (else the username): an explicit
/// `username` still wins, anonymous petnames are untouched.
fn fill_account_name(msg: &mut RoomJoinMessage, presence_name: Option<&str>) {
    if msg.username.is_none()
        && let Some(name) = presence_name
        && !name.trim().is_empty()
    {
        msg.username = Some(name.to_owned());
    }
}

/// L01: mint the viewer capability for the joining identity and attach it to
/// the direct `session:capabilities` event.
async fn attach_viewer_token(
    state: &WsState,
    account: Option<&Caller>,
    msg: &RoomJoinMessage,
    reply: &mut JoinReply,
) {
    let Some(room) = reply.room_id.as_deref() else {
        return;
    };
    let join_user = account
        .map(|caller| caller.user_id().to_owned())
        .or_else(|| msg.user_id.clone());
    let Some(user) = join_user else {
        return;
    };
    bakawatch_realtime::hub::local_media::attach_viewer_token(
        state.hub(),
        room,
        &user,
        &mut reply.direct,
    )
    .await;
}

/// Log a rejected join with the reason carried by the direct reply.
fn log_join_rejection(direct: &[Value]) {
    let reason = direct.iter().find_map(|event| {
        serde_json::from_value::<RoomJoinRejectedMessage>(event.clone())
            .ok()
            .filter(|rejected| rejected.msg_type == "room:join:rejected")
            .map(|rejected| rejected.payload.reason)
    });
    if let Some(reason) = reason {
        tracing::debug!(outcome = "rejected", reason = %reason, "room join");
    }
}

/// The identity's room role from the `session:capabilities` reply.
fn joined_role(direct: &[Value]) -> Role {
    direct
        .iter()
        .filter_map(|event| {
            serde_json::from_value::<SessionCapabilitiesMessage>(event.clone()).ok()
        })
        .find(|capabilities| capabilities.msg_type == "session:capabilities")
        .map_or(Role::Guest, |capabilities| capabilities.payload.role)
}

/// Remember the gate context for later mutations: the joined surface and the
/// identity's room role from `session:capabilities`, the rate-limit identity,
/// and the proven caller for `room:delete` (T25).
fn record_join_identity(
    sock: &mut SocketState,
    msg: &RoomJoinMessage,
    account: Option<&Caller>,
    direct: &[Value],
    payload: &Value,
) {
    sock.session_kind = msg.session_kind;
    sock.role = joined_role(direct);
    sock.user_id = account
        .map(|caller| caller.user_id().to_owned())
        .or_else(|| msg.user_id.clone());
    if let Ok(parsed) = parse_join_payload(payload) {
        sock.caller = resolve_caller(&parsed, account.cloned()).ok();
    }
}
