use serde_json::Value;
use tokio::sync::mpsc;

use super::super::{FanoutEvent, WsState};
use super::{InboundEnvelope, SocketState, decode_envelope, send_values};
use crate::media::local::viewer::issue_viewer_capability;
use crate::realtime::delete::delete_room;
use crate::realtime::dispatch::join::join_display_fields_valid;
use crate::realtime::dispatch::router::error_event;
use crate::realtime::dispatch::s2c::room_deleted_event;
use crate::realtime::dispatch::{parse_join_payload, resolve_caller};
use crate::realtime::gate::{self, UNAUTHORIZED_CODE};
use crate::realtime::state::{Role, now_ms};
use crate::storage::RoomRegistry;
use crate::ws::schema::c2s_room::{RoomDeleteMessage, RoomJoinMessage};

/// Run `room:delete` from the owner only (T25): confirm check, store
/// deletion, `room:deleted` fan-out to every socket in the room (the
/// transport then closes them), and registry cleanup.
pub(super) async fn handle_room_delete(
    state: &WsState,
    out_tx: &mpsc::Sender<axum::extract::ws::Message>,
    sock: &mut SocketState,
    envelope: &InboundEnvelope,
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
        return send_values(out_tx, &[error_event("invalid_payload", None)]).await;
    };
    if !gate::authorize(sock.session_kind, sock.role, "room:delete") {
        return send_values(out_tx, &[error_event(UNAUTHORIZED_CODE, None)]).await;
    }
    // Decode through the C2S struct: a shape violation nacks
    // `invalid_payload`, like the earlier `confirm` read did.
    let msg: RoomDeleteMessage = match decode_envelope(envelope) {
        Ok(msg) => msg,
        Err(_) => return send_values(out_tx, &[error_event("invalid_payload", None)]).await,
    };
    let confirm = msg.confirm.as_deref().unwrap_or_default();
    let Some(store) = state.store() else {
        return send_values(out_tx, &[error_event("internal", None)]).await;
    };
    if !crate::realtime::delete::confirm_matches(&room, confirm) {
        return send_values(out_tx, &[error_event("confirm_mismatch", None)]).await;
    }
    let saved = match state.meta() {
        Some(meta) => match meta.find_room(&room).await {
            Ok(Some(saved)) => saved,
            Ok(None) => return send_values(out_tx, &[error_event("room_not_found", None)]).await,
            Err(_) => return send_values(out_tx, &[error_event("internal", None)]).await,
        },
        None => match store.get_room_state(&room).await {
            Ok(Some(saved)) => saved,
            Ok(None) => return send_values(out_tx, &[error_event("room_not_found", None)]).await,
            Err(_) => return send_values(out_tx, &[error_event("internal", None)]).await,
        },
    };
    let _ = saved;
    let Some(actor) = sock.caller.clone() else {
        return send_values(out_tx, &[error_event("internal", None)]).await;
    };
    let outcome = match state.meta() {
        Some(meta) => delete_room(store, meta, &room, &actor).await,
        // No metadata (tests): the Valkey store backs both seams.
        None => delete_room(store, store, &room, &actor).await,
    };
    match outcome {
        Ok(_) => {
            state
                .fanout()
                .publish(FanoutEvent::room(&room, room_deleted_event(&room)));
            state.registry().remove_room(&room).await;
            tracing::info!(
                room = %crate::telemetry::redact("roomId", &room),
                "room deleted"
            );
            true
        }
        Err(err) => send_values(out_tx, &[error_event(err.code(), None)]).await,
    }
}

/// Run `room:join`: resolve the account caller, run the backend flow, send
/// the direct replies, register membership, and fan out `room:control`.
pub(super) async fn handle_join(
    state: &WsState,
    out_tx: &mpsc::Sender<axum::extract::ws::Message>,
    sock: &mut SocketState,
    session: &Option<tower_sessions::Session>,
    envelope: &InboundEnvelope,
) -> bool {
    let account = state.account_caller(session).await;
    // Decode through the C2S struct. A shape violation follows the earlier
    // parse-failure path: the flow answers `room:join:rejected` /
    // `slug_invalid`, never `room:error` (only overlong display fields use
    // the `invalid_payload` path below).
    let mut msg: RoomJoinMessage = match decode_envelope(envelope) {
        Ok(msg) => msg,
        Err(_) => {
            return send_values(
                out_tx,
                &[crate::realtime::dispatch::join::rejected_event(
                    crate::realtime::dispatch::join::JoinReject::SlugInvalid,
                    None,
                )],
            )
            .await;
        }
    };
    let mut payload = envelope.payload();
    // Accounts join under their display name (else the username): an
    // explicit `username` still wins, anonymous petnames are untouched.
    if msg.username.is_none()
        && let Some(profile) = state.account_profile(session).await
    {
        let name = crate::auth::accounts::presence_name(
            profile.display_name.as_deref(),
            &profile.username,
        );
        if !name.trim().is_empty() {
            msg.username = Some(name.to_owned());
            payload["username"] = Value::String(name.to_owned());
        }
    }
    if !join_display_fields_valid(msg.username.as_deref(), msg.avatar_style.as_deref()) {
        return send_values(out_tx, &[error_event("invalid_payload", None)]).await;
    }
    let events = state
        .backend()
        .handle_join(
            &payload,
            account.clone(),
            state.serve_config(),
            now_ms(),
            state.meta(),
        )
        .await;
    // Split the triple: snapshot + capabilities answer the sender directly,
    // `room:control` is fanned out so the whole room sees the new member.
    let mut direct = Vec::with_capacity(events.len());
    let mut room_id: Option<String> = None;
    let mut control: Option<Value> = None;
    for event in &events {
        match event["type"].as_str() {
            Some("room:snapshot") => {
                room_id = event["roomId"].as_str().map(str::to_owned);
                direct.push(event.clone());
            }
            Some("room:control") => control = Some(event.clone()),
            _ => direct.push(event.clone()),
        }
    }
    // L01: mint the viewer capability for the joining identity and attach
    // it to the direct `session:capabilities` event. The bound IP stays
    // empty here (the join path never sees the peer address) and locks to
    // the first range-request IP.
    if let Some(room) = room_id.as_deref() {
        let join_user = account
            .as_ref()
            .map(|caller| caller.user_id().to_owned())
            .or_else(|| {
                payload
                    .get("userId")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            });
        if let (Some(store), Some(user)) = (state.store(), join_user)
            && let Ok(vt) = issue_viewer_capability(store, room, &user).await
        {
            for event in &mut direct {
                if event["type"].as_str() == Some("session:capabilities") {
                    event["payload"]["viewerToken"] = Value::String(vt.clone());
                }
            }
        }
    }
    if !send_values(out_tx, &direct).await {
        return false;
    }
    let Some(room) = room_id else {
        // Join rejected: the direct reply already carries the reason.
        if let Some(reason) = direct.iter().find_map(|event| {
            (event["type"].as_str() == Some("room:join:rejected"))
                .then(|| event["payload"]["reason"].as_str().unwrap_or("unknown"))
        }) {
            tracing::debug!(outcome = "rejected", reason = %reason, "room join");
        }
        return true;
    };
    // Remember the gate context for later mutations: the joined surface and
    // the identity's room role from `session:capabilities`. The surface
    // comes from the decoded struct; the role from the direct reply.
    sock.session_kind = msg.session_kind;
    sock.role = direct
        .iter()
        .find(|event| event["type"].as_str() == Some("session:capabilities"))
        .and_then(|event| serde_json::from_value::<Role>(event["payload"]["role"].clone()).ok())
        .unwrap_or(Role::Guest);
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
    state.registry().join(&room, sock.id).await;
    tracing::debug!(
        outcome = "joined",
        room = %crate::telemetry::redact("roomId", &room),
        session_kind = ?sock.session_kind,
        role = ?sock.role,
        "room join"
    );
    super::super::ticker::ensure_started(&room, state.clone());
    if let Some(control) = control {
        state.fanout().publish(FanoutEvent::room(&room, control));
    }
    true
}
