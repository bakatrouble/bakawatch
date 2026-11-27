//! Local-file media handlers: decode, gate, then hand the work to
//! `bakawatch_realtime::hub::local_media` and send what comes back.

use tokio::sync::mpsc;

use super::{SocketState, send_values};
use crate::WsState;
use bakawatch_realtime::dispatch::router::error_event;
use bakawatch_realtime::hub::local_media::ReadyMeta;
use bakawatch_schema::room::rules::gate::UNAUTHORIZED_CODE;

impl WsState {
    // Run a C2S `local-media:chunk`: route the provider's answer to the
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
        &self,
        out_tx: &mpsc::Sender<axum::extract::ws::Message>,
        sock: &mut SocketState,
        msg: &bakawatch_schema::ws::LocalMediaChunkMessage,
    ) -> bool {
        if !sock.session_kind.authorize(sock.role, "local-media:chunk") {
            return send_values(out_tx, vec![error_event(UNAUTHORIZED_CODE, None)]).await;
        }
        let events = (self.hub()).accept_chunk_json(
            sock.id,
            &msg.request_id,
            msg.local_media_id.as_deref(),
            msg.data.as_deref(),
            msg.error.as_deref(),
        );
        send_values(out_tx, events).await
    }
    /// Run a binary-frame `local-media:chunk` (fast path). Malformed frames
    /// are dropped; the provider gets no reply.
    pub(crate) async fn handle_binary_chunk(
        &self,
        out_tx: &mpsc::Sender<axum::extract::ws::Message>,
        sock: &mut SocketState,
        frame: &[u8],
    ) -> bool {
        if !sock.session_kind.authorize(sock.role, "local-media:chunk") {
            return send_values(out_tx, vec![error_event(UNAUTHORIZED_CODE, None)]).await;
        }
        (self.hub()).accept_chunk_frame(sock.id, frame);
        true
    }
    // Run a C2S `local-media:ready`: publish the relay meta, record the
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
        &self,
        out_tx: &mpsc::Sender<axum::extract::ws::Message>,
        sock: &mut SocketState,
        msg: &bakawatch_schema::ws::LocalMediaReadyMessage,
    ) -> bool {
        if !sock.session_kind.authorize(sock.role, "local-media:ready") {
            return send_values(out_tx, vec![error_event(UNAUTHORIZED_CODE, None)]).await;
        }
        let media_id = msg.local_media_id.trim().to_owned();
        if media_id.is_empty() {
            return send_values(out_tx, vec![error_event("invalid_payload", None)]).await;
        }
        let Some((room, owner)) = sock.room_and_owner(msg.envelope.room_slug()) else {
            return send_values(out_tx, vec![error_event("invalid_payload", None)]).await;
        };
        if !msg.ready.unwrap_or(true) {
            (self.hub()).mark_unready(&room, &media_id, sock.id);
            return true;
        }
        let meta = ReadyMeta {
            name: msg.name.clone().unwrap_or_default(),
            size_bytes: msg.size_bytes,
            content_type: msg.content_type.clone(),
        };
        let events = (self.hub())
            .mark_ready(&room, &owner, sock.id, &media_id, meta)
            .await;
        send_values(out_tx, events).await
    }
    // Run a C2S `viewer:remint`: rotate the range-route capability for the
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
        &self,
        out_tx: &mpsc::Sender<axum::extract::ws::Message>,
        sock: &mut SocketState,
        msg: &bakawatch_schema::ws::ViewerRemintMessage,
    ) -> bool {
        let room = msg
            .envelope
            .room_slug()
            .or_else(|| sock.rooms.iter().next().cloned());
        let events = (self.hub())
            .viewer_remint(room.as_deref(), sock.user_id.as_deref(), sock.role)
            .await;
        send_values(out_tx, events).await
    }
}

impl SocketState {
    /// The room and the sender's identity for a local-media message, or `None`
    /// when either is missing.
    fn room_and_owner(&self, slug: Option<String>) -> Option<(String, String)> {
        let room = slug.or_else(|| self.rooms.iter().next().cloned())?;
        let owner = self.user_id.clone()?;
        Some((room, owner))
    }
}
