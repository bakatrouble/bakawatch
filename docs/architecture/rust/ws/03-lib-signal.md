# WS state and WebRTC signaling

Modules: `crates/ws/src/lib.rs`, `crates/ws/src/signal.rs`.

| Module | Dependencies |
| --- | --- |
| `lib.rs` | `axum`, `tower_sessions`, `std::{ops::Deref, sync::Arc}`, `bakawatch_auth::session::accounts::{AccountResolver, AccountSession}`, `bakawatch_realtime::{config::WsConfig, hub::RoomHub}`, `bakawatch_schema::shared::FanoutEvent` |
| `signal.rs` | `tokio::sync::mpsc`, `bakawatch_realtime::dispatch::router::error_event`, `bakawatch_schema::{shared::FanoutEvent, ws}`, `super::{WsState, inbound::SocketState}` |

## `lib.rs` — `WsState` and the router

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `WsState` | `#[derive(Clone, Debug)] pub struct` | `hub: RoomHub`, `socket_config: SocketConfig`, `accounts: Option<Arc<dyn AccountResolver>>`. Cloned into every socket task. | — |
| `impl Deref for WsState` | `type Target = RoomHub; fn deref(&self) -> &RoomHub` | The engine is reached through the state (`store()`, `fanout()`, `registry()`, `backend()`, `router()`, `serve_config()`, drain methods). | None. |
| `WsState::new` | `pub fn new(hub: RoomHub) -> Self` | Default socket config, no account resolver. | None. |
| `WsState::hub` | `pub fn hub(&self) -> &RoomHub` | The engine hub. | None. |
| `WsState::with_socket_config` | `pub fn with_socket_config(mut self, config: SocketConfig) -> Self` (`cfg(feature = "test-helpers")`) | Test support: overrides heartbeat intervals and caps (tests run the heartbeat fast). Not compiled into the normal library build. | None. |
| `WsState::with_fanout_capacity` | `pub fn with_fanout_capacity(self, capacity: usize) -> Self` | Rebuilds the hub with a different broadcast capacity (queue-cap flood test). | None. |
| `WsState::with_serve_config` | `pub fn with_serve_config(self, serve: WsConfig) -> Self` | Replaces the engine config (production wires the real one). | None. |
| `WsState::socket_config` | `pub fn socket_config(&self) -> &SocketConfig` | Per-socket config applied to new connections. | None. |
| `WsState::with_account_resolver` | `pub fn with_account_resolver(mut self, resolver: Arc<dyn AccountResolver>) -> Self` | Installs the session resolver (`SessionAccounts` in production). | None. |
| `WsState::account_session` | `pub async fn account_session(&self, session: Option<&Session>) -> Option<AccountSession>` | Resolves the session on every call, so a logout or disabled account takes effect at the next `room:join`. `None` without a session or resolver. | One SQL read per call via the resolver. |
| `router` | `pub fn router(state: WsState) -> Router` | `GET /api/ws`, state attached. The binary layers the session cookie on this router. | None. |

Re-exports: `MaybeSession`, `SocketState`, `dispatch_inbound_envelope`,
`handle_binary_chunk` (crate-only), `handle_webrtc_signal`, `signal_event`,
`target_in_room`, the signaling constants, heartbeat items (`HeartbeatConfig`,
`PING_INTERVAL`, `PONG_TIMEOUT`, `clock_message`, `now_ms`), queue items
(`OUTBOUND_QUEUE_CAP`, `RECENT_REQUEST_IDS_CAP`, `RequestIdDedupe`),
`handle_socket`, and the transport items (`CLOSE_*`, `SocketConfig`,
`ws_handler`).

## `signal.rs` — P2P WebRTC signaling passthrough

C2S `local-media:webrtc:signal {localMediaId, targetUserId, signal}` is
validated and forwarded as S2C `local-media:webrtc:signal {localMediaId,
fromUserId, signal}` to the target user's sockets only — never fanned out to the
room, never stored. Signaling is allowed for every role in the room, including
guests (a viewer must be able to answer the provider); the target must be a
participant of the same room, and the `webrtc:signal` bucket (60 cells / 20 s,
cost 4 cells per message) runs in the router first.

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `SIGNAL_MESSAGE_TYPE` | `pub const &str = "local-media:webrtc:signal"` | Canonical C2S/S2C name. | — |
| `TARGET_NOT_IN_ROOM_CODE` | `pub const &str = "target_not_in_room"` | `room:error` code for an unknown room or non-participant target. | — |
| `SDP_MAX_LEN` | `pub const usize = 256 * 1024` | SDP bound. | — |
| `CANDIDATE_MAX_LEN` | `pub const usize = 8 * 1024` | ICE candidate bound. | — |
| `SDP_MID_MAX_LEN` | `pub const usize = 64` | ICE media id bound. | — |
| `SDP_MLINE_INDEX_MAX` | `pub const i64 = 64` | ICE media index bound. | — |
| `USER_ID_MAX_LEN` | `pub const usize = 128` | Identity bound (shared with `userIdSchema`). | — |
| `LOCAL_MEDIA_ID_MAX_LEN` | `pub const usize = 128` | Media id bound. | — |
| `ParsedSignal` | `#[derive(Clone, Debug, PartialEq, Eq)] pub struct` | `local_media_id`, `target_user_id`, `signal_type: SignalType`, `sdp`, `candidate`, `sdp_mid`, `sdp_mline_index`. | — |
| `SignalError` | `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum` | Only `InvalidPayload`. | — |
| `bounded_str` | `fn bounded_str(raw: &str, max: usize) -> Option<String>` (private) | Trim; empty or over the bound → `None`. | None. |
| `parse_signal_message` | `pub fn parse_signal_message(msg: &LocalMediaSignalMessage) -> Result<ParsedSignal, SignalError>` | Validates the inline fields; unknown fields were already ignored by the struct decode. | None. |
| `parse_signal_fields` | `fn parse_signal_fields(local_media_id, target_user_id, signal: &SignalBody) -> Result<ParsedSignal, SignalError>` (private) | Bounds each optional field; `sdp_mline_index` must be `0..=64`. | None. |
| `signal_event` | `pub fn signal_event(room_id: &str, from_user_id: &str, parsed: &ParsedSignal) -> ServerMessage` | Rebuilds the typed S2C message from the validated fields with the sender as `fromUserId` (unknown C2S fields stripped). | None. |
| `target_in_room` | `pub async fn target_in_room(state: &WsState, room: &str, target: &str) -> bool` | Read-only: loads the room and checks `participants.contains_key(target)`; unknown rooms and non-participants both `false`. Never writes. | One store read. |
| `reply` | `fn reply(out_tx, event: &Value) -> bool` (private) | `try_send` a text frame; `false` on a full queue. | Queue write. |
| `handle_webrtc_signal` | `pub async fn handle_webrtc_signal(state: &WsState, out_tx, sock: &mut SocketState, msg: &LocalMediaSignalMessage) -> bool` | Validates, resolves the room (envelope slug, else first joined room) and sender, checks the target is a participant, then publishes `FanoutEvent::room_target` to the target user. Replies `invalid_payload` / `target_not_in_room` only on rejection; accepted signals are fire-and-forget. | Fan-out publish, one store read, possible direct nack. |
