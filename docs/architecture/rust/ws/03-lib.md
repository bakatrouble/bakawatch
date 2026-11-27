# WS state and router

Module: `crates/ws/src/lib.rs`.

| Module | Dependencies |
| --- | --- |
| `lib.rs` | `axum`, `tower_sessions`, `std::{ops::Deref, sync::Arc}`, `bakawatch_auth::session::accounts::{AccountResolver, AccountSession}`, `bakawatch_realtime::{config::WsConfig, hub::RoomHub}`, `bakawatch_schema::shared::FanoutEvent` |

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
`handle_binary_chunk` (crate-only), heartbeat items (`HeartbeatConfig`,
`PING_INTERVAL`, `PONG_TIMEOUT`, `clock_message`, `now_ms`), queue items
(`OUTBOUND_QUEUE_CAP`, `RECENT_REQUEST_IDS_CAP`, `RequestIdDedupe`),
`handle_socket`, and the transport items (`CLOSE_*`, `SocketConfig`,
`ws_handler`).
