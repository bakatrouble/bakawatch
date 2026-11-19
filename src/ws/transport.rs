//! `GET /api/ws` upgrade handler and the per-socket loop.
//!
//! Each socket runs two tasks: a forwarder (this module) that reads inbound
//! frames, heartbeat ticks, room-scoped fan-out events, and the drain signal,
//! and a writer that owns the sink and drains a bounded mpsc queue into TCP.
//! Producers use `try_send` only, so a slow peer fills the 64-slot queue and
//! is dropped with close code 1013 instead of blocking the server.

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
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, oneshot};
use tower_sessions::Session;
use tracing::Instrument as _;

use super::{
    MaybeSession, RequestIdDedupe, WsState, clock_message,
    heartbeat::HeartbeatConfig,
    inbound::{SocketState, dispatch_inbound_envelope, room_for_envelope},
    now_ms,
    queue::{OUTBOUND_QUEUE_CAP, RECENT_REQUEST_IDS_CAP},
};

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
    /// Outbound queue slots (PLAN §2.2: 64).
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

/// Run one socket until it closes, times out, overflows, drains, or its
/// room is deleted.
///
/// The writer task owns the sink; this task ends by sending the final close
/// reason through a oneshot and dropping the queue sender, after which the
/// writer emits the close frame and closes the socket.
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
                        if let Ok(envelope) =
                            serde_json::from_str::<super::InboundEnvelope>(&text)
                        {
                            let fresh = match envelope.request_id.clone() {
                                Some(id) => dedupe.insert(id),
                                None => true,
                            };
                            // Duplicate requestIds are silently ignored: no
                            // ack, no dispatch. Kept simple per T08; no cached
                            // ack is stored. The span carries the message type
                            // and the room slug only, never the payload.
                            let room = room_for_envelope(&sock, &envelope);
                            let ws_span = crate::telemetry::ws_message_span(
                                &envelope.msg_type,
                                room.as_deref(),
                            );
                            if fresh && !dispatch_inbound_envelope(
                                &state, &out_tx, &mut sock, &session, envelope,
                            )
                            .instrument(ws_span)
                            .await
                            {
                                break (
                                    close_frame(CLOSE_QUEUE_FULL, "outbound queue full"),
                                    true,
                                );
                            }
                        }
                        // Unparsable frames are ignored; nothing is echoed.
                    }
                    Ok(Message::Binary(data)) => {
                        // G03 fast path: binary chunk frame for the parked
                        // provider read. Malformed frames are dropped inside
                        // the handler (documented in relay); only a full
                        // outbound queue closes the socket.
                        let room = sock.rooms.iter().next().cloned();
                        if !super::handle_binary_chunk(&state, &out_tx, &mut sock, &data)
                            .instrument(crate::telemetry::ws_message_span(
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
                            .map(|t| t.elapsed().as_millis().min(u128::from(u64::MAX)) as u64)
                            .unwrap_or(0);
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
                    .try_send(Message::Ping(Bytes::from_static(b"bakasync")))
                    .is_err()
                {
                    break (close_frame(CLOSE_QUEUE_FULL, "outbound queue full"), true);
                }
            }
            event = fanout_rx.recv() => {
                match event {
                    Ok(event) => {
                        // Room-filtered fan-out: broadcast events reach every
                        // socket, room events only their members (PLAN §1),
                        // and targeted events only the target user's sockets.
                        if !event.delivers_to(&sock.rooms, sock.user_id.as_deref()) {
                            continue;
                        }
                        if event.value["type"] == "room:deleted" {
                            // The room is gone (T25 owns the deletion); the
                            // message above is the last frame this socket sends.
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

    state.registry().leave_all(sock.id).await;
    state.note_rooms_quiet(&sock.rooms).await; // SYNC-160: stamp emptied rooms.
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
mod tests {
    use std::sync::{Arc, Mutex};

    use tracing_subscriber::layer::{Context, SubscriberExt as _};

    /// Captures span fields and recorded values for span-shape assertions.
    #[derive(Clone, Default)]
    struct FieldProbe {
        seen: Arc<Mutex<Vec<(String, String)>>>,
    }

    struct ProbeVisitor {
        seen: Arc<Mutex<Vec<(String, String)>>>,
    }

    impl tracing::field::Visit for ProbeVisitor {
        fn record_debug(&mut self, f: &tracing::field::Field, v: &dyn std::fmt::Debug) {
            self.seen
                .lock()
                .expect("probe")
                .push((f.name().to_owned(), format!("{v:?}")));
        }
        fn record_str(&mut self, f: &tracing::field::Field, v: &str) {
            self.seen
                .lock()
                .expect("probe")
                .push((f.name().to_owned(), v.to_owned()));
        }
    }

    impl<S> tracing_subscriber::Layer<S> for FieldProbe
    where
        S: tracing::Subscriber,
    {
        fn on_new_span(
            &self,
            attrs: &tracing::span::Attributes<'_>,
            _id: &tracing::span::Id,
            _ctx: Context<'_, S>,
        ) {
            attrs.record(&mut ProbeVisitor {
                seen: self.seen.clone(),
            });
        }

        fn on_record(
            &self,
            _id: &tracing::span::Id,
            values: &tracing::span::Record<'_>,
            _ctx: Context<'_, S>,
        ) {
            values.record(&mut ProbeVisitor {
                seen: self.seen.clone(),
            });
        }
    }

    /// Run `f` under the probe subscriber and return the captured fields.
    fn span_fields(f: impl FnOnce()) -> Vec<(String, String)> {
        let probe = FieldProbe::default();
        let seen = probe.seen.clone();
        let subscriber = tracing_subscriber::registry().with(probe);
        tracing::subscriber::with_default(subscriber, f);
        seen.lock().expect("probe").clone()
    }

    #[test]
    fn ws_message_span_carries_type_room_and_outcome() {
        let slug = "breathlessly-affable-adjutant";
        let seen = span_fields(|| {
            let span = crate::telemetry::ws_message_span("room:join", Some(slug));
            span.record("ws_outcome", "ok");
        });
        assert!(
            seen.iter()
                .any(|(k, v)| k == "ws_message_type" && v == "room:join"),
            "{seen:?}"
        );
        assert!(
            seen.iter().any(|(k, v)| k == "room" && v == slug),
            "{seen:?}"
        );
        assert!(
            seen.iter().any(|(k, v)| k == "ws_outcome" && v == "ok"),
            "{seen:?}"
        );
        // Unknown room leaves the field empty instead of hashing anything.
        let seen = span_fields(|| {
            let span = crate::telemetry::ws_message_span("room:join", None);
            span.record("ws_outcome", "ok");
        });
        assert!(
            seen.iter().all(|(k, _)| k != "room"),
            "room must stay empty when unknown: {seen:?}"
        );
    }
}
