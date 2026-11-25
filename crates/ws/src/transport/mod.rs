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
use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, oneshot};
use tower_sessions::Session;
use tracing::Instrument as _;

use bakawatch_realtime::dispatch::router::error_event;
use bakawatch_schema::shared::FanoutEvent;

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

/// How the forwarder loop ended: the close frame to emit and whether the
/// closing handshake still waits for the peer's reply.
struct SocketExit {
    frame: CloseFrame,
    wait_for_reply: bool,
}

impl SocketExit {
    fn new(code: u16, reason: &'static str, wait_for_reply: bool) -> Self {
        Self {
            frame: close_frame(code, reason),
            wait_for_reply,
        }
    }

    fn queue_full() -> Self {
        Self::new(CLOSE_QUEUE_FULL, "outbound queue full", true)
    }

    fn peer_gone() -> Self {
        Self::new(1000, "bye", false)
    }
}

/// Queue one outbound message; `Some` closes the socket when the queue is full.
fn send_or_close(out_tx: &mpsc::Sender<Message>, msg: Message) -> Option<SocketExit> {
    if out_tx.try_send(msg).is_err() {
        return Some(SocketExit::queue_full());
    }
    None
}

/// Heartbeat deadlines and the clock reply sent after each pong.
struct Heartbeat {
    last_pong: Instant,
    last_ping_at: Option<Instant>,
}

impl Heartbeat {
    fn new() -> Self {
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

/// Writer task: drains the queue into the sink, then emits exactly one close
/// frame from the forwarder's oneshot.
fn spawn_writer(
    mut sink: SplitSink<WebSocket, Message>,
    mut out_rx: mpsc::Receiver<Message>,
    close_rx: oneshot::Receiver<CloseFrame>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        while let Some(msg) = out_rx.recv().await {
            if sink.send(msg).await.is_err() {
                return;
            }
        }
        let frame = close_rx.await.unwrap_or_else(|_| close_frame(1000, "bye"));
        // Exactly one close frame. A second `sink.close()` raced with the
        // peer's close reply and produced TCP RSTs that discarded this frame.
        // The sink is dropped here; the forwarder completes the closing
        // handshake before dropping the stream.
        let _ = sink.send(Message::Close(Some(frame))).await;
    })
}

/// Borrowed per-socket pieces every frame handler needs.
struct FrameContext<'a> {
    state: &'a WsState,
    out_tx: &'a mpsc::Sender<Message>,
    session: &'a Option<Session>,
    dedupe: &'a mut RequestIdDedupe,
    heartbeat: &'a mut Heartbeat,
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
        // simple per T08; no cached ack is stored. The span carries the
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

    /// Binary chunk frame for the parked provider read (G03 fast path).
    async fn binary_frame(&self, sock: &mut SocketState, data: &[u8]) -> Option<SocketExit> {
        // Malformed frames are dropped inside the handler (documented in
        // relay); only a full outbound queue closes the socket.
        let room = sock.rooms.iter().next().cloned();
        let ok = super::handle_binary_chunk(self.state, self.out_tx, sock, data)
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
        // The room is gone (T25 owns the deletion); the message above is the
        // last frame this socket sends.
        if is_room_deleted(&event) {
            if let Some(exit) =
                send_or_close(self.out_tx, Message::Text(event.value.to_string().into()))
            {
                return Some(exit);
            }
            return Some(SocketExit::new(1000, "room deleted", true));
        }
        send_or_close(self.out_tx, Message::Text(event.value.to_string().into()))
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
    serde_json::from_value::<bakawatch_schema::shared::RoomDeletedMessage>(event.value.clone())
        .is_ok_and(|msg| msg.msg_type == "room:deleted")
}

/// One thing the forwarder loop woke up for.
enum LoopEvent {
    Frame(Option<Result<Message, axum::Error>>),
    Tick,
    Fanout(Result<FanoutEvent, tokio::sync::broadcast::error::RecvError>),
    Shutdown,
}

/// Wait for the next frame, heartbeat tick, fan-out event, or drain signal.
async fn next_event(
    stream: &mut SplitStream<WebSocket>,
    ticker: &mut tokio::time::Interval,
    fanout_rx: &mut tokio::sync::broadcast::Receiver<FanoutEvent>,
    shutdown_rx: &mut tokio::sync::watch::Receiver<bool>,
) -> LoopEvent {
    tokio::select! {
        message = stream.next() => LoopEvent::Frame(message),
        _ = ticker.tick() => LoopEvent::Tick,
        event = fanout_rx.recv() => LoopEvent::Fanout(event),
        _ = shutdown_rx.changed() => LoopEvent::Shutdown,
    }
}

impl LoopEvent {
    /// Run the wakeup: `Some` exits the forwarder loop.
    async fn run(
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
            LoopEvent::Fanout(event) => ctx.fanout(sock, event).await,
            LoopEvent::Shutdown => Some(SocketExit::new(CLOSE_DRAINING, "server draining", true)),
        }
    }
}

/// Complete the closing handshake (RFC 6455 section 7.1.1): read until the
/// peer's close reply so no unread data remains when the socket is dropped.
/// Dropping with unread data makes the kernel send RST, which can discard our
/// queued Close frame before the peer reads it.
async fn complete_close_handshake(stream: &mut SplitStream<WebSocket>) {
    let _ = tokio::time::timeout(CLOSE_HANDSHAKE_TIMEOUT, async {
        while let Some(message) = stream.next().await {
            if matches!(message, Ok(Message::Close(_)) | Err(_)) {
                break;
            }
        }
    })
    .await;
}

/// Record the departure, emit the close frame, and complete the closing
/// handshake when the peer still owes a reply.
async fn close_socket(
    state: &WsState,
    sock: &SocketState,
    exit: SocketExit,
    close_tx: oneshot::Sender<CloseFrame>,
    out_tx: mpsc::Sender<Message>,
    writer: tokio::task::JoinHandle<()>,
    stream: &mut SplitStream<WebSocket>,
) {
    bakawatch_realtime::hub::local_media::provider_socket_closed(state.hub(), sock.id);
    let departed = state.registry().leave_all(sock.id).await;
    state.note_participants_left(&departed).await; // Drop rows, announce the room.
    state.note_rooms_quiet(&sock.rooms).await; // Stamp emptied rooms.
    tracing::info!(
        socket_id = sock.id,
        close_code = exit.frame.code,
        rooms = sock.rooms.len(),
        "ws disconnected"
    );
    let wait_for_reply = exit.wait_for_reply;
    let _ = close_tx.send(exit.frame);
    drop(out_tx);
    let _ = writer.await;
    if wait_for_reply {
        complete_close_handshake(stream).await;
    }
}

/// Run one socket until it closes, times out, overflows, drains, or its
/// room is deleted.
///
/// The writer task owns the sink; this task ends by sending the final close
/// reason through a oneshot and dropping the queue sender, after which the
/// writer emits the close frame and closes the socket.
pub async fn handle_socket(socket: WebSocket, state: WsState, session: Option<Session>) {
    let config = state.socket_config().clone();
    let (sink, mut stream) = socket.split();
    let (out_tx, out_rx) = mpsc::channel::<Message>(config.outbound_cap.max(1));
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

    let writer = spawn_writer(sink, out_rx, close_rx);

    let mut ticker = tokio::time::interval(config.heartbeat.ping_interval);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut heartbeat = Heartbeat::new();

    let exit = loop {
        let mut ctx = FrameContext {
            state: &state,
            out_tx: &out_tx,
            session: &session,
            dedupe: &mut dedupe,
            heartbeat: &mut heartbeat,
        };
        let event = next_event(&mut stream, &mut ticker, &mut fanout_rx, &mut shutdown_rx).await;
        let next = event
            .run(&mut ctx, &mut sock, config.heartbeat.pong_timeout)
            .await;
        if let Some(exit) = next {
            break exit;
        }
        if state.is_draining() {
            break SocketExit::new(CLOSE_DRAINING, "server draining", true);
        }
    };

    close_socket(&state, &sock, exit, close_tx, out_tx, writer, &mut stream).await;
}

#[cfg(test)]
mod tests;
