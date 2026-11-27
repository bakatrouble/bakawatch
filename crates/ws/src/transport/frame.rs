//! Per-frame dispatch and the forwarder's wakeup events.

use std::time::{Duration, Instant};

use axum::{
    body::Bytes,
    extract::ws::{Message, WebSocket},
};
use futures_util::StreamExt as _;
use serde_json::Value;
use tokio::sync::mpsc;
use tower_sessions::Session;
use tracing::Instrument as _;

use bakawatch_realtime::dispatch::router::error_event;
use bakawatch_schema::shared::FanoutEvent;
use bakawatch_schema::ws::{ClientMessage, ServerMessage};

use crate::WsState;
use crate::inbound::{SocketState, dispatch_inbound_envelope, room_for_message};

use super::close::{SocketExit, send_or_close};
use super::heartbeat::{clock_message, now_ms};
use super::notices;
use super::queue::RequestIdDedupe;
use super::{CLOSE_DRAINING, CLOSE_PONG_TIMEOUT};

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
            error_event("invalid_payload", None).into_text().into(),
        ))
        .is_ok()
}

/// Heartbeat deadlines and the clock reply sent after each pong.
pub(super) struct Heartbeat {
    last_pong: Instant,
    last_ping_at: Option<Instant>,
}

impl Heartbeat {
    pub(super) fn new() -> Self {
        Self {
            last_pong: Instant::now(),
            last_ping_at: None,
        }
    }

    /// Arm the next ping, or end the socket when the pong deadline passed.
    fn tick(&mut self, pong_timeout: Duration) -> Option<SocketExit> {
        if self.last_pong.elapsed() > pong_timeout {
            return Some(SocketExit::new(CLOSE_PONG_TIMEOUT, "pong timeout", true));
        }
        self.last_ping_at = Some(Instant::now());
        None
    }

    fn clock_after_pong(&mut self) -> Message {
        self.last_pong = Instant::now();
        let rtt_ms = self.last_ping_at.map_or(0, |t| {
            u64::try_from(t.elapsed().as_millis()).unwrap_or(u64::MAX)
        });
        Message::Text(clock_message(now_ms(), rtt_ms).into())
    }
}

/// Borrowed per-socket pieces every frame handler needs.
pub(super) struct FrameContext<'a> {
    pub(super) state: &'a WsState,
    pub(super) out_tx: &'a mpsc::Sender<Message>,
    pub(super) session: &'a Option<Session>,
    pub(super) dedupe: &'a mut RequestIdDedupe,
    pub(super) heartbeat: &'a mut Heartbeat,
}

impl FrameContext<'_> {
    /// Parse one text frame and dispatch it. `None` means the loop continues.
    async fn text_frame(&mut self, sock: &mut SocketState, text: &str) -> Option<SocketExit> {
        // Unparsable frames are ignored; nothing is echoed.
        let value: Value = serde_json::from_str(text).ok()?;
        // Inbound frames parse once into the typed union. A failed parse
        // answers `invalid_payload` when a `type` is present (unknown or
        // removed types land here too) and is ignored otherwise, like the
        // envelope parse which requires `type`.
        let msg: ClientMessage = if let Ok(msg) = serde_json::from_value(value.clone()) {
            msg
        } else {
            // Frames without a `type` stay ignored, as the envelope parse
            // requires it.
            let msg_type = value.get("type").and_then(Value::as_str)?;
            if nack_unparsable(self.out_tx, sock, self.dedupe, &value, msg_type) {
                return None;
            }
            return Some(SocketExit::queue_full());
        };
        let fresh = match msg.request_id() {
            Some(id) => self.dedupe.insert(id.to_owned()),
            None => true,
        };
        // Duplicate requestIds are silently ignored: no ack, no dispatch. Kept
        // simple per WS transport; no cached ack is stored. The span carries the
        // message type and the room slug only, never the payload.
        let room = room_for_message(sock, &msg);
        let ws_span =
            bakawatch_telemetry::ws_span::ws_message_span(msg.message_type(), room.as_deref());
        if fresh
            && !Box::pin(dispatch_inbound_envelope(
                self.state,
                self.out_tx,
                sock,
                self.session,
                msg,
            ))
            .instrument(ws_span)
            .await
        {
            return Some(SocketExit::queue_full());
        }
        None
    }

    /// Binary chunk frame for the parked provider read (fast path).
    async fn binary_frame(&self, sock: &mut SocketState, data: &[u8]) -> Option<SocketExit> {
        // Malformed frames are dropped inside the handler (documented in
        // relay); only a full outbound queue closes the socket.
        let room = sock.rooms.iter().next().cloned();
        let ok = crate::handle_binary_chunk(self.state, self.out_tx, sock, data)
            .instrument(bakawatch_telemetry::ws_span::ws_message_span(
                "local-media:chunk",
                room.as_deref(),
            ))
            .await;
        if ok {
            None
        } else {
            Some(SocketExit::queue_full())
        }
    }

    async fn fanout(
        &self,
        sock: &mut SocketState,
        event: Result<FanoutEvent, tokio::sync::broadcast::error::RecvError>,
    ) -> Option<SocketExit> {
        let event = match event {
            Ok(event) => event,
            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => return None,
            Err(tokio::sync::broadcast::error::RecvError::Closed) => {
                return Some(SocketExit::new(1000, "bye", true));
            }
        };
        // Room-filtered fan-out: broadcast events reach every socket, room
        // events only their members, and targeted events only the target
        // user's sockets.
        if !event.delivers_to(&sock.rooms, sock.user_id.as_deref()) {
            return None;
        }
        notices::apply_targeted_notice(&event, sock, self.state.registry()).await;
        // The room is gone (owns the deletion); the message above is the
        // last frame this socket sends.
        if is_room_deleted(&event) {
            if let Some(exit) =
                send_or_close(self.out_tx, Message::Text(event.value.into_text().into()))
            {
                return Some(exit);
            }
            return Some(SocketExit::new(1000, "room deleted", true));
        }
        send_or_close(self.out_tx, Message::Text(event.value.into_text().into()))
    }

    async fn frame(&mut self, sock: &mut SocketState, message: Message) -> Option<SocketExit> {
        match message {
            Message::Text(text) => self.text_frame(sock, &text).await,
            Message::Binary(data) => self.binary_frame(sock, &data).await,
            Message::Ping(data) => send_or_close(self.out_tx, Message::Pong(data)),
            Message::Pong(_) => send_or_close(self.out_tx, self.heartbeat.clock_after_pong()),
            // Peer initiated the close; our reply completes it.
            Message::Close(_) => Some(SocketExit::peer_gone()),
        }
    }
}

fn is_room_deleted(event: &FanoutEvent) -> bool {
    matches!(event.value, ServerMessage::RoomDeleted(_))
}

/// One thing the forwarder loop woke up for.
pub(super) enum LoopEvent {
    Frame(Option<Result<Message, axum::Error>>),
    Tick,
    /// Boxed: a `FanoutEvent` carries the typed message, so the enum arm would
    /// outweigh the others.
    Fanout(Box<Result<FanoutEvent, tokio::sync::broadcast::error::RecvError>>),
    Shutdown,
}

/// Wait for the next frame, heartbeat tick, fan-out event, or drain signal.
pub(super) async fn next_event(
    stream: &mut futures_util::stream::SplitStream<WebSocket>,
    ticker: &mut tokio::time::Interval,
    fanout_rx: &mut tokio::sync::broadcast::Receiver<FanoutEvent>,
    shutdown_rx: &mut tokio::sync::watch::Receiver<bool>,
) -> LoopEvent {
    tokio::select! {
        message = stream.next() => LoopEvent::Frame(message),
        _ = ticker.tick() => LoopEvent::Tick,
        event = fanout_rx.recv() => LoopEvent::Fanout(Box::new(event)),
        _ = shutdown_rx.changed() => LoopEvent::Shutdown,
    }
}

impl LoopEvent {
    /// Run the wakeup: `Some` exits the forwarder loop.
    pub(super) async fn run(
        self,
        ctx: &mut FrameContext<'_>,
        sock: &mut SocketState,
        pong_timeout: Duration,
    ) -> Option<SocketExit> {
        match self {
            LoopEvent::Frame(Some(Ok(message))) => ctx.frame(sock, message).await,
            // Peer is gone; no reply to wait for.
            LoopEvent::Frame(Some(Err(_)) | None) => Some(SocketExit::peer_gone()),
            LoopEvent::Tick => ctx.heartbeat.tick(pong_timeout).or_else(|| {
                send_or_close(ctx.out_tx, Message::Ping(Bytes::from_static(b"bakawatch")))
            }),
            LoopEvent::Fanout(event) => ctx.fanout(sock, *event).await,
            LoopEvent::Shutdown => Some(SocketExit::new(CLOSE_DRAINING, "server draining", true)),
        }
    }
}
