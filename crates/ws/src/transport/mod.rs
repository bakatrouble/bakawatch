//! `GET /api/ws` upgrade handler and the per-socket loop.
//!
//! Each socket runs two tasks: a forwarder (this module) that reads inbound
//! frames, heartbeat ticks, room-scoped fan-out events, and the drain signal,
//! and a writer that owns the sink and drains a bounded mpsc queue into TCP.
//! Producers use `try_send` only, so a slow peer fills the 64-slot queue and
//! is dropped with close code 1013 instead of blocking the server.

pub(crate) mod heartbeat;
pub(crate) mod notices;
pub(crate) mod queue;

use axum::{
    body::Bytes,
    extract::{
        State,
        ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade},
    },
    http::StatusCode,
    response::{IntoResponse, Response},
};
use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, oneshot};
use tower_sessions::Session;
use tracing::Instrument as _;

use bakawatch_realtime::dispatch::router::error_event;

use super::{
    MaybeSession, RequestIdDedupe, WsState, clock_message,
    inbound::{SocketState, dispatch_inbound_envelope, room_for_message},
    now_ms,
};
use bakawatch_schema::ws::ClientMessage;
use heartbeat::HeartbeatConfig;
use queue::{OUTBOUND_QUEUE_CAP, RECENT_REQUEST_IDS_CAP};

/// Close code when the per-socket outbound queue overflows (try again later).
pub const CLOSE_QUEUE_FULL: u16 = 1013;
/// Close code when the server is draining (service restart).
pub const CLOSE_DRAINING: u16 = 1012;
/// Close code after a pong timeout (endpoint going away).
pub const CLOSE_PONG_TIMEOUT: u16 = 1001;

/// Time spent waiting for the peer's close reply during the closing
/// handshake before dropping the socket anyway.
pub const CLOSE_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(2);

/// Per-socket tuning. Passed by value so tests can shrink the heartbeat.
#[derive(Clone, Debug)]
pub struct SocketConfig {
    /// Ping interval and pong timeout.
    pub heartbeat: HeartbeatConfig,
    /// Outbound queue slots (64).
    pub outbound_cap: usize,
    /// Remembered `requestId`s per socket.
    pub dedupe_cap: usize,
}

impl Default for SocketConfig {
    fn default() -> Self {
        Self {
            heartbeat: HeartbeatConfig::default(),
            outbound_cap: OUTBOUND_QUEUE_CAP,
            dedupe_cap: RECENT_REQUEST_IDS_CAP,
        }
    }
}

fn close_frame(code: u16, reason: &'static str) -> CloseFrame {
    CloseFrame {
        code,
        reason: reason.into(),
    }
}

/// Upgrade `GET /api/ws`. Rejects with 503 while the server is draining.
///
/// `session` is empty without the session layer (tests, or a server started
/// without Valkey): those sockets join anonymously only.
pub async fn ws_handler(
    State(state): State<WsState>,
    MaybeSession(session): MaybeSession,
    ws: WebSocketUpgrade,
) -> Response {
    if state.is_draining() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    ws.on_upgrade(move |socket| handle_socket(socket, state, session))
}

/// Reply `invalid_payload` for a text frame whose `type` is present but
/// whose body does not parse (unknown or removed type, or a bad shape).
/// Returns `false` when the outbound queue overflowed and the socket must
/// close with 1013. Duplicate `requestId`s are silently ignored: no ack, no
/// dispatch — the same dedupe the typed path runs.
fn nack_unparsable(
    out_tx: &mpsc::Sender<Message>,
    sock: &SocketState,
    dedupe: &mut RequestIdDedupe,
    value: &Value,
    msg_type: &str,
) -> bool {
    let fresh = match value.get("requestId").and_then(Value::as_str) {
        Some(id) => dedupe.insert(id.to_owned()),
        None => true,
    };
    if !fresh {
        return true;
    }
    // The span carries the message type and the room slug only, never the
    // payload.
    let room = value
        .get("roomId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| sock.rooms.iter().next().cloned());
    let ws_span = bakawatch_telemetry::ws_span::ws_message_span(msg_type, room.as_deref());
    let _entered = ws_span.enter();
    tracing::Span::current().record("ws_outcome", "invalid_payload");
    bakawatch_telemetry::ws_span::record_nack("invalid_payload");
    out_tx
        .try_send(Message::Text(
            error_event("invalid_payload", None).to_string().into(),
        ))
        .is_ok()
}

/// Run one socket until it closes, times out, overflows, drains, or its
/// room is deleted.
///
/// The writer task owns the sink; this task ends by sending the final close
/// reason through a oneshot and dropping the queue sender, after which the
/// writer emits the close frame and closes the socket.
#[allow(
    clippy::cast_possible_truncation,
    reason = "RTT millis are clamped to u64 range above."
)]
#[allow(
    clippy::too_many_lines,
    reason = "socket state machine; arms share the sink/stream/dedupe locals."
)]
pub async fn handle_socket(socket: WebSocket, state: WsState, session: Option<Session>) {
    let config = state.socket_config().clone();
    let (mut sink, mut stream) = socket.split();
    let (out_tx, mut out_rx) = mpsc::channel::<Message>(config.outbound_cap.max(1));
    let mut fanout_rx = state.subscribe();
    let mut shutdown_rx = state.shutdown_watcher();
    let mut dedupe = RequestIdDedupe::new(config.dedupe_cap);
    let (close_tx, close_rx) = oneshot::channel::<CloseFrame>();
    let mut sock = SocketState::new(state.registry().alloc_socket());
    tracing::info!(
        socket_id = sock.id,
        has_session = session.is_some(),
        "ws connected"
    );

    let writer = tokio::spawn(async move {
        while let Some(msg) = out_rx.recv().await {
            if sink.send(msg).await.is_err() {
                return;
            }
        }
        let frame = close_rx.await.unwrap_or_else(|_| close_frame(1000, "bye"));
        // Exactly one close frame. A second `sink.close()` raced with the
        // peer's close reply and produced TCP RSTs that discarded this frame.
        // The sink is dropped here; the forwarder below completes the
        // closing handshake before dropping the stream.
        let _ = sink.send(Message::Close(Some(frame))).await;
    });

    let mut ticker = tokio::time::interval(config.heartbeat.ping_interval);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut last_pong = Instant::now();
    let mut last_ping_at: Option<Instant> = None;

    let (reason, wait_for_reply) = loop {
        tokio::select! {
            message = stream.next() => {
                let Some(message) = message else {
                    // Peer is gone; no reply to wait for.
                    break (close_frame(1000, "bye"), false);
                };
                match message {
                    Ok(Message::Text(text)) => {
                        let value: Value = match serde_json::from_str(&text) {
                            Ok(value) => value,
                            // Unparsable frames are ignored; nothing is echoed.
                            Err(_) => continue,
                        };
                        // Inbound frames parse once into the typed union. A
                        // failed parse answers `invalid_payload` when a
                        // `type` is present (unknown or removed types land
                        // here too) and is ignored otherwise, like the
                        // envelope parse which requires `type`.
                        let msg: ClientMessage = if let Ok(msg) = serde_json::from_value(value.clone()) { msg } else {
                            // Unknown or removed types, or a bad shape:
                            // today's `invalid_payload` reply. Frames
                            // without a `type` stay ignored, as the
                            // envelope parse requires it.
                            let Some(msg_type) =
                                value.get("type").and_then(Value::as_str)
                            else {
                                continue;
                            };
                            if !nack_unparsable(&out_tx, &sock, &mut dedupe, &value, msg_type)
                            {
                                break (
                                    close_frame(CLOSE_QUEUE_FULL, "outbound queue full"),
                                    true,
                                );
                            }
                            continue;
                        };
                        let fresh = match msg.request_id() {
                            Some(id) => dedupe.insert(id.to_owned()),
                            None => true,
                        };
                        // Duplicate requestIds are silently ignored: no
                        // ack, no dispatch. Kept simple per T08; no cached
                        // ack is stored. The span carries the message type
                        // and the room slug only, never the payload.
                        let room = room_for_message(&sock, &msg);
                        let ws_span = bakawatch_telemetry::ws_span::ws_message_span(
                            msg.message_type(),
                            room.as_deref(),
                        );
                        if fresh && !Box::pin(dispatch_inbound_envelope(
                            &state, &out_tx, &mut sock, &session, msg,
                        ))
                        .instrument(ws_span)
                        .await
                        {
                            break (
                                close_frame(CLOSE_QUEUE_FULL, "outbound queue full"),
                                true,
                            );
                        }
                    }
                    Ok(Message::Binary(data)) => {
                        // G03 fast path: binary chunk frame for the parked
                        // provider read. Malformed frames are dropped inside
                        // the handler (documented in relay); only a full
                        // outbound queue closes the socket.
                        let room = sock.rooms.iter().next().cloned();
                        if !super::handle_binary_chunk(&state, &out_tx, &mut sock, &data)
                            .instrument(bakawatch_telemetry::ws_span::ws_message_span(
                                "local-media:chunk",
                                room.as_deref(),
                            ))
                            .await
                        {
                            break (
                                close_frame(CLOSE_QUEUE_FULL, "outbound queue full"),
                                true,
                            );
                        }
                    }
                    Ok(Message::Ping(data)) => {
                        if out_tx.try_send(Message::Pong(data)).is_err() {
                            break (
                                close_frame(CLOSE_QUEUE_FULL, "outbound queue full"),
                                true,
                            );
                        }
                    }
                    Ok(Message::Pong(_)) => {
                        last_pong = Instant::now();
                        let rtt_ms = last_ping_at
                            .map_or(0, |t| t.elapsed().as_millis().min(u128::from(u64::MAX)) as u64);
                        let clock = Message::Text(
                            clock_message(now_ms(), rtt_ms).into(),
                        );
                        if out_tx.try_send(clock).is_err() {
                            break (
                                close_frame(CLOSE_QUEUE_FULL, "outbound queue full"),
                                true,
                            );
                        }
                    }
                    Ok(Message::Close(_)) => {
                        // Peer initiated the close; our reply completes it.
                        break (close_frame(1000, "bye"), false);
                    }
                    Err(_) => {
                        // Transport is dead; no reply to wait for.
                        break (close_frame(1000, "bye"), false);
                    }
                }
            }
            _ = ticker.tick() => {
                if last_pong.elapsed() > config.heartbeat.pong_timeout {
                    break (close_frame(CLOSE_PONG_TIMEOUT, "pong timeout"), true);
                }
                last_ping_at = Some(Instant::now());
                if out_tx
                    .try_send(Message::Ping(Bytes::from_static(b"bakawatch")))
                    .is_err()
                {
                    break (close_frame(CLOSE_QUEUE_FULL, "outbound queue full"), true);
                }
            }
            event = fanout_rx.recv() => {
                match event {
                    Ok(event) => {
                        // Room-filtered fan-out: broadcast events reach every
                        // socket, room events only their members,
                        // and targeted events only the target user's sockets.
                        if !event.delivers_to(&sock.rooms, sock.user_id.as_deref()) {
                            continue;
                        }
                        notices::apply_targeted_notice(&event, &mut sock, state.registry()).await;
                        // The room is gone (T25 owns the deletion); the
                        // message above is the last frame this socket sends.
                        // The type is read through the typed S2C struct.
                        let room_deleted = serde_json::from_value::<
                            bakawatch_schema::shared::RoomDeletedMessage,
                        >(event.value.clone())
                        .is_ok_and(|msg| msg.msg_type == "room:deleted");
                        if room_deleted {
                            if out_tx
                                .try_send(Message::Text(event.value.to_string().into()))
                                .is_err()
                            {
                                break (
                                    close_frame(CLOSE_QUEUE_FULL, "outbound queue full"),
                                    true,
                                );
                            }
                            break (close_frame(1000, "room deleted"), true);
                        }
                        let text = Message::Text(event.value.to_string().into());
                        if out_tx.try_send(text).is_err() {
                            break (
                                close_frame(CLOSE_QUEUE_FULL, "outbound queue full"),
                                true,
                            );
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => {
                        break (close_frame(1000, "bye"), true);
                    }
                }
            }
            _ = shutdown_rx.changed() => {
                break (close_frame(CLOSE_DRAINING, "server draining"), true);
            }
        }
        if state.is_draining() {
            break (close_frame(CLOSE_DRAINING, "server draining"), true);
        }
    };

    bakawatch_realtime::hub::local_media::provider_socket_closed(state.hub(), sock.id);
    let departed = state.registry().leave_all(sock.id).await;
    state.note_participants_left(&departed).await; // Drop rows, announce the room.
    state.note_rooms_quiet(&sock.rooms).await; // Stamp emptied rooms.
    tracing::info!(
        socket_id = sock.id,
        close_code = reason.code,
        rooms = sock.rooms.len(),
        "ws disconnected"
    );
    let _ = close_tx.send(reason);
    drop(out_tx);
    let _ = writer.await;
    if wait_for_reply {
        // Complete the closing handshake (RFC 6455 section 7.1.1): read until
        // the peer's close reply so no unread data remains when the socket is
        // dropped. Dropping with unread data makes the kernel send RST, which
        // can discard our queued Close frame before the peer reads it.
        let _ = tokio::time::timeout(CLOSE_HANDSHAKE_TIMEOUT, async {
            while let Some(message) = stream.next().await {
                if matches!(message, Ok(Message::Close(_)) | Err(_)) {
                    break;
                }
            }
        })
        .await;
    }
}

#[cfg(test)]
mod tests;
