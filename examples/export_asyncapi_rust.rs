//! Generate the AsyncAPI document with asyncapi-rust 0.5.0 (evaluation).
//!
//! Run: `cargo run --example export_asyncapi_rust`
//! Writes `docs/asyncapi/asyncapi-rust.json`. Payload types come from
//! [`bakasync::ws_schema`]; the envelope here is the crate-idiomatic flat
//! shape (`#[serde(tag = "type")]` + `#[serde(flatten)]`), NOT the nested
//! `{type, requestId?, sourceUserId?, payload}` object: per owner rule the
//! wire envelope may change, and the flat shape is what the derive supports.
//! Wire example: `{"type":"room:join","requestId":"r1","roomId":"..."}`.

use asyncapi_rust::{AsyncApi, ToAsyncApiMessage};
use bakasync::ws_schema::legacy::{
    PresenceBatchPayload, RoomErrorPayload, RoomJoinPayload, RoomSnapshotPayload, SessionKind,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Fields every WS frame carries, flattened into each message.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct FrameMeta {
    /// Client-supplied id used for `requestId` dedupe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    /// Sender identity, when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_user_id: Option<String>,
}

/// The four spike messages as one tagged enum (C2S + S2C mixed).
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema, ToAsyncApiMessage)]
#[serde(tag = "type")]
pub enum WsMessage {
    /// Join a room / claim a new slug (C2S).
    #[serde(rename = "room:join")]
    #[asyncapi(
        message_name = "roomJoin",
        summary = "room:join (C2S)",
        description = "Client-to-server room join / room creation request (PLAN §2.3)."
    )]
    RoomJoin {
        #[serde(flatten)]
        meta: FrameMeta,
        #[serde(flatten)]
        join: RoomJoinPayload,
    },
    /// Room structure snapshot (S2C).
    #[serde(rename = "room:snapshot")]
    #[asyncapi(
        message_name = "roomSnapshot",
        summary = "room:snapshot (S2C)",
        description = "Server-to-client room structure snapshot (PLAN §2.3)."
    )]
    RoomSnapshot {
        #[serde(flatten)]
        meta: FrameMeta,
        #[serde(flatten)]
        snapshot: RoomSnapshotPayload,
    },
    /// Per-user clock batch (S2C).
    #[serde(rename = "presence:batch")]
    #[asyncapi(
        message_name = "presenceBatch",
        summary = "presence:batch (S2C)",
        description = "Server-to-client per-user clock batch (PLAN §2.3)."
    )]
    PresenceBatch {
        #[serde(flatten)]
        meta: FrameMeta,
        #[serde(flatten)]
        batch: PresenceBatchPayload,
    },
    /// Room error (S2C).
    #[serde(rename = "room:error")]
    #[asyncapi(
        message_name = "roomError",
        summary = "room:error (S2C)",
        description = "Server-to-client room error: create_forbidden, slug_taken, playlist_limit (PLAN §2.3)."
    )]
    RoomError {
        #[serde(flatten)]
        meta: FrameMeta,
        #[serde(flatten)]
        error: RoomErrorPayload,
    },
}

/// Full channel spec: one server, one channel, send/receive operations.
#[allow(clippy::duplicated_attributes)]
#[derive(AsyncApi)]
#[asyncapi(
    title = "bakasync WebSocket API",
    version = "0.1.0",
    description = "Message flow for GET /api/ws (PLAN 2.3). HTTP stays in OpenAPI; this document covers WS only."
)]
#[asyncapi_messages(WsMessage)]
#[asyncapi_server(
    name = "homelab",
    host = "127.0.0.1:3000",
    protocol = "ws",
    description = "Single-node homelab deploy. Use wss behind TLS."
)]
#[asyncapi_channel(name = "roomChannel", address = "/api/ws")]
#[asyncapi_operation(name = "sendRoomJoin", action = "send", channel = "roomChannel")]
#[asyncapi_operation(
    name = "receiveRoomSnapshot",
    action = "receive",
    channel = "roomChannel"
)]
#[asyncapi_operation(
    name = "receivePresenceBatch",
    action = "receive",
    channel = "roomChannel"
)]
#[asyncapi_operation(name = "receiveRoomError", action = "receive", channel = "roomChannel")]
struct WsApi;

fn main() {
    // The import is exercised so dead-code lints stay quiet in this spike.
    let _ = SessionKind::Room;
    let spec = WsApi::asyncapi_spec();
    let json = serde_json::to_string_pretty(&spec).expect("spec to JSON");
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("docs/asyncapi/asyncapi-rust.json");
    std::fs::write(&path, json + "\n").expect("write spec");
    println!(
        "wrote {} ({} messages)",
        path.display(),
        WsMessage::asyncapi_message_names().len()
    );
}
