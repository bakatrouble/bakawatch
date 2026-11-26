//! Local-file media handlers: decode, gate, then hand the work to
//! `bakawatch_realtime::hub::{local_media, abr}` and send what comes back.

use tokio::sync::mpsc;

use super::{SocketState, send_values};
use crate::WsState;
use bakawatch_realtime::dispatch::router::error_event;
use bakawatch_realtime::hub::abr;
use bakawatch_realtime::hub::local_media::{self, ReadyMeta};
use bakawatch_realtime::room::gate::{self, UNAUTHORIZED_CODE};

// Run a C2S `local-media:chunk` (L01): route the provider's answer to the
// parked `local-media:read` request. Late or unknown `requestId`s are
// dropped silently; the provider gets no reply either way.
//
/// @channel /api/ws
/// Answer a parked local-media:read.
/// The provider's chunk for the read the server forwarded; the JSON form
/// carries the request id, media id and base64 bytes, and late or unknown
/// request ids are dropped without a reply.
/// @tag local-media
/// @send LocalMediaChunk: $LocalMediaChunkMessage
/// @openapi message LocalMediaChunk
/// name: local-media:chunk
pub(crate) async fn handle_local_chunk(
    state: &WsState,
    out_tx: &mpsc::Sender<axum::extract::ws::Message>,
    sock: &mut SocketState,
    msg: &bakawatch_schema::ws::LocalMediaChunkMessage,
) -> bool {
    if !gate::authorize(sock.session_kind, sock.role, "local-media:chunk") {
        return send_values(out_tx, &[error_event(UNAUTHORIZED_CODE, None)]).await;
    }
    let events = local_media::accept_chunk_json(
        state.hub(),
        sock.id,
        &msg.request_id,
        msg.local_media_id.as_deref(),
        msg.data.as_deref(),
        msg.error.as_deref(),
    );
    send_values(out_tx, &events).await
}

/// Run a binary-frame `local-media:chunk` (G03 fast path). Malformed frames
/// are dropped; the provider gets no reply.
pub(crate) async fn handle_binary_chunk(
    state: &WsState,
    out_tx: &mpsc::Sender<axum::extract::ws::Message>,
    sock: &mut SocketState,
    frame: &[u8],
) -> bool {
    if !gate::authorize(sock.session_kind, sock.role, "local-media:chunk") {
        return send_values(out_tx, &[error_event(UNAUTHORIZED_CODE, None)]).await;
    }
    local_media::accept_chunk_frame(state.hub(), sock.id, frame);
    true
}

// Run a C2S `local-media:ready` (L01): publish the relay meta, record the
// provider socket, and track the owner set. `ready: false` unmarks the
// socket and invalidates the room's viewers at zero presence.
//
/// @channel /api/ws
/// Announce a local file is ready.
/// Carries name, size, and content type so others can queue it.
/// @tag local-media
/// @send LocalMediaReady: $LocalMediaReadyMessage
/// @openapi message LocalMediaReady
/// name: local-media:ready
pub(crate) async fn handle_local_ready(
    state: &WsState,
    out_tx: &mpsc::Sender<axum::extract::ws::Message>,
    sock: &mut SocketState,
    msg: &bakawatch_schema::ws::LocalMediaReadyMessage,
) -> bool {
    if !gate::authorize(sock.session_kind, sock.role, "local-media:ready") {
        return send_values(out_tx, &[error_event(UNAUTHORIZED_CODE, None)]).await;
    }
    let media_id = msg.local_media_id.trim().to_owned();
    if media_id.is_empty() {
        return send_values(out_tx, &[error_event("invalid_payload", None)]).await;
    }
    let Some((room, owner)) = room_and_owner(sock, msg.envelope.room_slug()) else {
        return send_values(out_tx, &[error_event("invalid_payload", None)]).await;
    };
    if !msg.ready.unwrap_or(true) {
        local_media::mark_unready(state.hub(), &room, &media_id, sock.id);
        return true;
    }
    let meta = ReadyMeta {
        name: msg.name.clone().unwrap_or_default(),
        size_bytes: msg.size_bytes,
        content_type: msg.content_type.clone(),
    };
    let events =
        local_media::mark_ready(state.hub(), &room, &owner, sock.id, &media_id, meta).await;
    send_values(out_tx, &events).await
}

// Run a C2S `local-media:abr:publish` (L03): validate 1..=8 renditions and
// the sender's ownership, store the ABR record, and reply with
// `local-media:ready` for the parent.
//
/// @channel /api/ws
/// Publish local ABR renditions.
/// One entry per variant with size and optional display name.
/// @tag local-media
/// @send AbrPublish: $AbrPublishMessage
/// @openapi message AbrPublish
/// name: local-media:abr:publish
pub(crate) async fn handle_abr_publish(
    state: &WsState,
    out_tx: &mpsc::Sender<axum::extract::ws::Message>,
    sock: &mut SocketState,
    msg: &bakawatch_schema::ws::AbrPublishMessage,
) -> bool {
    if !gate::authorize(sock.session_kind, sock.role, "local-media:abr:publish") {
        return send_values(out_tx, &[error_event(UNAUTHORIZED_CODE, None)]).await;
    }
    let Some((room, owner)) = room_and_owner(sock, msg.envelope.room_slug()) else {
        return send_values(out_tx, &[error_event("invalid_payload", None)]).await;
    };
    let events = abr::publish(
        state.hub(),
        &room,
        &owner,
        &msg.parent_local_media_id,
        msg.duration_sec,
        &msg.variants,
    )
    .await;
    send_values(out_tx, &events).await
}

// Run a C2S `viewer:remint` (L01): rotate the range-route capability for the
// sender's identity and answer with `session:capabilities` + `viewerToken`.
//
/// @channel /api/ws
/// Ask the server to re-mint your viewer capability.
/// Rotates the range-route capability for the sender and answers with
/// `session:capabilities` carrying a fresh `viewerToken`; the provider
/// browser is not involved and no rejoin is needed.
/// @tag local-media
/// @send ViewerRemint: $ViewerRemintMessage
/// @openapi message ViewerRemint
/// name: viewer:remint
pub(crate) async fn handle_viewer_remint(
    state: &WsState,
    out_tx: &mpsc::Sender<axum::extract::ws::Message>,
    sock: &mut SocketState,
    msg: &bakawatch_schema::ws::ViewerRemintMessage,
) -> bool {
    let room = msg
        .envelope
        .room_slug()
        .or_else(|| sock.rooms.iter().next().cloned());
    let events = local_media::viewer_remint(
        state.hub(),
        room.as_deref(),
        sock.user_id.as_deref(),
        sock.role,
    )
    .await;
    send_values(out_tx, &events).await
}

/// The room and the sender's identity for a local-media message, or `None`
/// when either is missing.
fn room_and_owner(sock: &SocketState, slug: Option<String>) -> Option<(String, String)> {
    let room = slug.or_else(|| sock.rooms.iter().next().cloned())?;
    let owner = sock.user_id.clone()?;
    Some((room, owner))
}
