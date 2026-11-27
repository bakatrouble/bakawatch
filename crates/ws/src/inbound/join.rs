use serde_json::Value;
use tokio::sync::mpsc;

use super::super::{FanoutEvent, WsState};
use super::{SocketState, send_values};
use bakawatch_realtime::dispatch::join::join_display_fields_valid;
use bakawatch_realtime::dispatch::router::error_event;
use bakawatch_realtime::room::state::now_ms;
use bakawatch_schema::room::Role;
use bakawatch_schema::room::caller::Caller;
use bakawatch_schema::shared::RoomJoinMessage;
use bakawatch_schema::ws::ServerMessage;

/// The backend's direct join reply, split into its typed parts: the room
/// snapshot (carries the joined room id), the optional room control fan-out,
/// and everything answered directly on the joining socket.
struct JoinReply {
    room_id: Option<String>,
    control: Option<ServerMessage>,
    direct: Vec<ServerMessage>,
}

/// Split the triple: snapshot + capabilities answer the sender directly,
/// `room:control` is fanned out so the whole room sees the new member.
/// Events are classified by their typed variant.
fn split_join_events(events: Vec<ServerMessage>) -> JoinReply {
    let room_id = events.iter().find_map(|event| match event {
        ServerMessage::RoomSnapshot(snapshot) => Some(snapshot.room_id.clone()),
        _ => None,
    });
    let mut direct = Vec::with_capacity(events.len());
    let mut control = None;
    for event in events {
        if matches!(event, ServerMessage::RoomControl(_)) {
            control = Some(event);
        } else {
            direct.push(event);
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

/// The account this socket joins as, plus the message with its display name
/// filled in from that account.
struct JoinRequest {
    account: Option<Caller>,
    msg: RoomJoinMessage,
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

/// local-media: mint the viewer capability for the joining identity and attach it to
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
fn log_join_rejection(direct: &[ServerMessage]) {
    let reason = direct.iter().find_map(|event| match event {
        ServerMessage::RoomJoinRejected(rejected) => Some(rejected.payload.reason.as_str()),
        _ => None,
    });
    if let Some(reason) = reason {
        tracing::debug!(outcome = "rejected", reason = %reason, "room join");
    }
}

/// The identity's room role from the `session:capabilities` reply.
fn joined_role(direct: &[ServerMessage]) -> Role {
    direct
        .iter()
        .find_map(|event| match event {
            ServerMessage::SessionCapabilities(capabilities) => Some(capabilities.payload.role),
            _ => None,
        })
        .unwrap_or(Role::Guest)
}

impl WsState {
    /// @channel /api/ws
    /// Join a room.
    /// Authenticates as owner, member, or guest; answers with room:snapshot
    /// or room:join:rejected.
    /// @tag room
    /// @send RoomJoin: $RoomJoinMessage
    /// @openapi message RoomJoin
    /// name: room:join
    pub(crate) async fn handle_join(
        &self,
        out_tx: &mpsc::Sender<axum::extract::ws::Message>,
        sock: &mut SocketState,
        session: Option<&tower_sessions::Session>,
        msg: &RoomJoinMessage,
    ) -> bool {
        let JoinRequest { account, msg } = self.prepare_join(session, msg).await;
        // The message already parsed once into its typed struct at the
        // transport; a shape violation nacks `invalid_payload` there. Only
        // overlong display fields use the `invalid_payload` path below — every
        // other rejection follows the `room:join:rejected` flow.
        if !join_display_fields_valid(msg.username.as_deref()) {
            return send_values(out_tx, vec![error_event("invalid_payload", None)]).await;
        }
        // The backend decodes its `JoinPayload` from this value; unknown fields
        // (the `type` tag, the envelope meta) are ignored there.
        let payload = serde_json::to_value(&msg).unwrap_or(Value::Null);
        let events = self
            .backend()
            .handle_join(
                &payload,
                account.clone(),
                self.router().limits(),
                self.serve_config(),
                now_ms(),
            )
            .await;
        let mut reply = split_join_events(events);
        attach_viewer_token(self, account.as_ref(), &msg, &mut reply).await;
        // The gate context is read off the direct reply before it is handed to
        // the socket (sending consumes the messages).
        let Some(room_id) = reply.room_id.clone() else {
            // Join rejected: the direct reply carries the reason.
            log_join_rejection(&reply.direct);
            return send_values(out_tx, reply.direct).await;
        };
        sock.record_join_identity(&msg, account.as_ref(), &reply.direct);
        if !send_values(out_tx, std::mem::take(&mut reply.direct)).await {
            return false;
        }
        self.announce_join(sock, &room_id, reply.control).await;
        true
    }
}

impl WsState {
    async fn prepare_join(
        &self,
        session: Option<&tower_sessions::Session>,
        msg: &RoomJoinMessage,
    ) -> JoinRequest {
        let account_session = self.account_session(session).await;
        let account = account_session.as_ref().map(|a| a.caller.clone());
        let mut msg = msg.clone();
        fill_account_name(
            &mut msg,
            account_session.as_ref().map(|a| a.presence_name.as_str()),
        );
        JoinRequest { account, msg }
    }
}

impl WsState {
    /// Register the joined socket, start the room ticker, and fan out
    /// `room:control` so the whole room sees the new member.
    async fn announce_join(
        &self,
        sock: &mut SocketState,
        room: &str,
        control: Option<ServerMessage>,
    ) {
        sock.rooms.insert(room.to_owned());
        self.registry()
            .join(room, sock.id, sock.user_id.as_deref())
            .await;
        tracing::debug!(
            outcome = "joined",
            room = %bakawatch_telemetry::redact::redact("roomId", room),
            session_kind = ?sock.session_kind,
            role = ?sock.role,
            "room join"
        );
        bakawatch_realtime::hub::ticker::ensure_started(room, self.hub().clone());
        if let Some(control) = control {
            self.fanout().publish(FanoutEvent::room(room, control));
        }
    }
}

impl SocketState {
    /// Remember the gate context for later mutations: the joined surface, the
    /// identity's room role from `session:capabilities`, and the rate-limit
    /// identity.
    fn record_join_identity(
        &mut self,
        msg: &RoomJoinMessage,
        account: Option<&Caller>,
        direct: &[ServerMessage],
    ) {
        self.session_kind = msg.session_kind;
        self.role = joined_role(direct);
        self.user_id = account
            .map(|caller| caller.user_id().to_owned())
            .or_else(|| msg.user_id.clone());
    }
}
