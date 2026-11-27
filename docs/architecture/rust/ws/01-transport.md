# WS transport: upgrade, loop, queue, heartbeat, close

Modules: `crates/ws/src/transport/mod.rs`, `socket.rs`, `frame.rs`,
`close.rs`, `heartbeat.rs`, `queue.rs`, `notices.rs`.

| Module | Dependencies |
| --- | --- |
| `transport/mod.rs` | `axum` (`State`, `WebSocketUpgrade`), `std::time`, `super::{MaybeSession, WsState}`, `heartbeat`, `queue` |
| `transport/socket.rs` | `axum::extract::ws`, `futures_util`, `tokio::{sync::{mpsc, oneshot}, time}`, `tower_sessions`, `crate::{WsState, inbound::SocketState}`, `super::{close, frame, queue}` |
| `transport/frame.rs` | `std::time`, `axum`, `futures_util::StreamExt`, `serde_json`, `tokio::sync::mpsc`, `tower_sessions`, `tracing`, `bakawatch_realtime::dispatch::router`, `bakawatch_schema::{shared, ws}`, `bakawatch_telemetry::ws_span`, `crate::{WsState, inbound}`, `super::{close, heartbeat, notices, queue}` |
| `transport/close.rs` | `axum::extract::ws`, `futures_util`, `tokio::sync::{mpsc, oneshot}`, `crate::{WsState, inbound::SocketState}`, `super::{CLOSE_*}` |
| `transport/heartbeat.rs` | `std::time`, `bakawatch_schema::ws::ServerMessage` |
| `transport/queue.rs` | `std::collections::{HashSet, VecDeque}` |
| `transport/notices.rs` | `serde_json`, `bakawatch_realtime::hub::rooms::RoomRegistry`, `bakawatch_schema::shared`, `crate::inbound::SocketState` |

## `transport/mod.rs` — upgrade handler and tuning

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `CLOSE_QUEUE_FULL` | `pub const u16 = 1013` | Outbound queue overflow. | — |
| `CLOSE_DRAINING` | `pub const u16 = 1012` | Server draining (restart). | — |
| `CLOSE_PONG_TIMEOUT` | `pub const u16 = 1001` | Peer stopped answering pings. | — |
| `CLOSE_HANDSHAKE_TIMEOUT` | `pub const Duration = 2s` | How long the closing handshake waits for the peer's close reply. | — |
| `SocketConfig` | `#[derive(Clone, Debug)] pub struct` | `heartbeat: HeartbeatConfig`, `outbound_cap: usize`, `dedupe_cap: usize`. | — |
| `impl Default for SocketConfig` | `fn default() -> Self` | 20 s/30 s heartbeat, 64 queue slots, 256 remembered ids. | None. |
| `ws_handler` | `pub async fn ws_handler(State(state): State<WsState>, MaybeSession(session): MaybeSession, ws: WebSocketUpgrade) -> Response` | Rejects with `503` while the hub is draining; otherwise `ws.on_upgrade(handle_socket)`. `session` is `None` without the session layer (tests, or a server without Valkey); such sockets join anonymously. | Starts the per-socket future. |

## `transport/socket.rs` — writer task and forwarder

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `spawn_writer` | `fn spawn_writer(sink: SplitSink<WebSocket, Message>, out_rx: mpsc::Receiver<Message>, close_rx: oneshot::Receiver<CloseFrame>) -> tokio::task::JoinHandle<()>` (private) | `tokio::spawn`: drains `out_rx` into the sink; when the queue closes, awaits the close frame (default `1000 "bye"` if the sender was dropped) and sends exactly one `Close`. A sink send error ends the task. The sink is dropped inside the task; the forwarder completes the closing handshake before dropping the stream. | Spawns a task; writes to the socket. |
| `handle_socket` | `pub async fn handle_socket(socket: WebSocket, state: WsState, session: Option<Session>)` | Splits the socket, creates the outbound mpsc channel (`outbound_cap.max(1)`), subscribes to the fan-out broadcast and the shutdown watch, creates `RequestIdDedupe`, allocates a socket id (`registry().alloc_socket()`), spawns the writer, sets a `tokio::time::interval` with `MissedTickBehavior::Delay`, and loops `next_event` → `run` until an exit is returned or the hub reports draining (then `CLOSE_DRAINING "server draining"`). Finally calls `close_socket`. | Starts the writer task; logs `ws connected` / `ws disconnected` with the socket id; joins/leaves the registry through the handlers; ends the socket. |

No `Result` is returned: every exit path is a close frame plus logging.

## `transport/frame.rs` — per-frame dispatch and loop wakeups

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `nack_unparsable` | `fn nack_unparsable(out_tx, sock, dedupe, value: &Value, msg_type: &str) -> bool` (private) | For a text frame whose `type` is present but whose body does not parse: dedupes `requestId` silently, records `ws_outcome = invalid_payload` and a nack counter, queues a `room:error invalid_payload`. Returns `false` when the queue overflowed. | Span + queue write. |
| `Heartbeat` | `pub(super) struct { last_pong: Instant, last_ping_at: Option<Instant> }` | Heartbeat deadlines. | — |
| `Heartbeat::new` | `pub(super) fn new() -> Self` | `last_pong = now`, no ping yet. | None. |
| `Heartbeat::tick` | `fn tick(&mut self, pong_timeout: Duration) -> Option<SocketExit>` | If `last_pong.elapsed() > pong_timeout` → exit `1001 "pong timeout"` (wait for reply). Otherwise records the ping time. | None. |
| `Heartbeat::clock_after_pong` | `fn clock_after_pong(&mut self) -> Message` | Resets `last_pong`, computes RTT from the last ping, returns the `session:clock` text frame (`serverNowMs`, `rttMs`). | None. |
| `FrameContext` | `pub(super) struct` | Borrowed per-socket pieces: state, out queue, session, dedupe, heartbeat. | — |
| `FrameContext::text_frame` | `async fn text_frame(&mut self, sock, text: &str) -> Option<SocketExit>` (private) | Parses JSON; unparsable frame with no `type` is ignored; a typed decode failure with a `type` is nacked; dedupes `requestId`; opens a `ws.inbound` span; calls `dispatch_inbound_envelope`. Queue overflow → `SocketExit::queue_full`. | Parses, may queue a nack, runs handlers. |
| `FrameContext::binary_frame` | `async fn binary_frame(&self, sock, data: &[u8]) -> Option<SocketExit>` (private) | Calls `handle_binary_chunk` under a `local-media:chunk` span. Malformed frames are dropped inside the handler; only a full queue closes. | May deliver a parked provider read. |
| `FrameContext::fanout` | `async fn fanout(&self, sock, event: Result<FanoutEvent, RecvError>) -> Option<SocketExit>` (private) | `Lagged` → ignore; `Closed` → `1000 "bye"`; drops events that do not `deliver_to` this socket's rooms/user; applies targeted notices; forwards `event.value.into_text()`. A `ServerMessage::RoomDeleted` event is forwarded, then the socket exits `1000 "room deleted"`. | Queues fan-out text frames. |
| `FrameContext::frame` | `async fn frame(&mut self, sock, message: Message) -> Option<SocketExit>` (private) | Text → `text_frame`; Binary → `binary_frame`; Ping → queue `Pong`; Pong → queue the clock message; Close → `peer_gone()`. | Queue writes. |
| `is_room_deleted` | `fn is_room_deleted(&FanoutEvent) -> bool` (private) | Matches the `ServerMessage::RoomDeleted` variant (no JSON decode). | None. |
| `LoopEvent` | `pub(super) enum` | `Frame(Option<Result<Message, axum::Error>>)`, `Tick`, `Fanout(Box<Result<FanoutEvent, RecvError>>)` (boxed: the typed message is large), `Shutdown`. | — |
| `next_event` | `pub(super) async fn next_event(stream, ticker, fanout_rx, shutdown_rx) -> LoopEvent` | `tokio::select!` over the four wakeups. | Waits. |
| `impl LoopEvent::run` | `pub(super) async fn run(self, ctx: &mut FrameContext, sock: &mut SocketState, pong_timeout: Duration) -> Option<SocketExit>` | Frame `Ok` → `ctx.frame`; frame `Err`/end-of-stream → `peer_gone`; Tick → `heartbeat.tick` or queue a `Ping` with payload `bakawatch`; Fanout → `ctx.fanout`; Shutdown → `1012 "server draining"`. | Queue writes. |

## `transport/close.rs` — close decisions and handshake

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `close_frame` | `pub(super) fn close_frame(code: u16, reason: &'static str) -> CloseFrame` | Builds a close frame. | None. |
| `SocketExit` | `pub(super) struct { frame: CloseFrame, wait_for_reply: bool }` | End reason. | — |
| `SocketExit::new` | `pub(super) fn new(code, reason, wait_for_reply) -> Self` | Constructor. | None. |
| `SocketExit::queue_full` | `pub(super) fn queue_full() -> Self` | `1013 "outbound queue full"`, waits for reply. | None. |
| `SocketExit::peer_gone` | `pub(super) fn peer_gone() -> Self` | `1000 "bye"`, no wait. | None. |
| `send_or_close` | `pub(super) fn send_or_close(out_tx, msg: Message) -> Option<SocketExit>` | `try_send`; a full queue returns `queue_full()`. Never blocks. | Queue write. |
| `complete_close_handshake` | `async fn complete_close_handshake(stream: &mut SplitStream<WebSocket>)` (private) | Reads until the peer's close or an error, capped at `CLOSE_HANDSHAKE_TIMEOUT`; avoids a kernel RST discarding the queued Close frame. | Reads the socket up to 2 s. |
| `close_socket` | `pub(super) async fn close_socket(state, sock, exit, close_tx, out_tx, writer, stream)` | Marks the provider socket closed for local media, leaves all rooms (`registry().leave_all`), drops departed participant rows and announces the room, stamps emptied rooms (`note_rooms_quiet`), logs `ws disconnected`, sends the frame to the writer via the oneshot, drops `out_tx`, awaits the writer, then completes the handshake when required. | Registry/store writes; one log line. |

## `transport/heartbeat.rs` — ping/pong and the clock message

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `PING_INTERVAL` | `pub const Duration = 20s` | Interval between server pings. | — |
| `PONG_TIMEOUT` | `pub const Duration = 30s` | Time without a pong before the socket is dropped. | — |
| `HeartbeatConfig` | `#[derive(Clone, Copy, Debug)] pub struct` | `ping_interval`, `pong_timeout`. | — |
| `impl Default for HeartbeatConfig` | `fn default() -> Self` | The constants above. | None. |
| `now_ms` | `pub fn now_ms() -> u64` | Unix epoch milliseconds, saturating at `u64::MAX`. | None. |
| `clock_message` | `pub fn clock_message(server_now_ms: u64, rtt_ms: u64) -> String` | `session:clock` envelope `{type, payload:{serverNowMs, rttMs}}`; no `requestId` (server-initiated). The client applies the NTP-style offset itself. | None. |

## `transport/queue.rs` — outbound cap and request dedupe

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `OUTBOUND_QUEUE_CAP` | `pub const usize = 64` | Queued-but-unsent messages per socket; the 65th `try_send` fails and the socket closes with 1013. | — |
| `RECENT_REQUEST_IDS_CAP` | `pub const usize = 256` | Remembered `requestId`s per socket. | — |
| `RequestIdDedupe` | `#[derive(Debug)] pub struct { seen: HashSet<String>, order: VecDeque<String>, cap: usize }` | Bounded FIFO set. | — |
| `RequestIdDedupe::new` | `pub fn new(cap: usize) -> Self` | Cap at least 1. | None. |
| `RequestIdDedupe::insert` | `pub fn insert(&mut self, id: String) -> bool` | `true` for a fresh id, `false` for a duplicate; evicts the oldest when full. | Mutates the set. |
| `RequestIdDedupe::len` | `pub fn len(&self) -> usize` | Ids currently remembered. | None. |
| `RequestIdDedupe::is_empty` | `pub fn is_empty(&self) -> bool` | Whether empty. | None. |
| `impl Default` | `fn default() -> Self` | `new(256)`. | None. |

## `transport/notices.rs` — targeted notices applied before forwarding

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `apply_targeted_notice` | `pub async fn apply_targeted_notice(event: &FanoutEvent, sock: &mut SocketState, registry: &RoomRegistry)` | Only events with both a room and a target user are considered. `ServerMessage::RoomKicked` removes the room from `sock.rooms` and calls `registry.leave`; `ServerMessage::SessionCapabilities` updates `sock.role` from the payload. Everything else is left alone. | Registry write for kicks. |

## Socket state diagram

```mermaid
stateDiagram-v2
    [*] --> Connected: upgrade accepted
    Connected --> Closing: draining 1012
    Connected --> Closing: pong timeout 1001
    Connected --> Closing: outbound queue full 1013
    Connected --> Closing: peer close 1000 bye
    Connected --> Closing: room deleted 1000
    Connected --> Closing: fan-out channel closed 1000 bye
    Closing --> Closed: writer sent exactly one Close frame
    Closing --> Closed: peer close reply or 2 s handshake timeout
    Closed --> [*]
```

Queue rule: every producer uses `try_send`; a full 64-slot queue never blocks
the loop — it ends the socket with `1013`.
