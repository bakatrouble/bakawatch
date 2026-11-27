//! Local-file media on the hub: provider chunks, readiness, and viewer
//! capabilities. Functions return the events for the sender; room changes
//! publish through the hub.

use bakawatch_media::local::relay::{ChunkMessage, ChunkOutcome, IncomingChunk};
use bakawatch_media::local::viewer::issue_viewer_capability;
use bakawatch_schema::room::Role;
use bakawatch_schema::room::rules::gate::UNAUTHORIZED_CODE;
use bakawatch_schema::room::rules::state::now_ms;
use bakawatch_schema::shared::FanoutEvent;
use bakawatch_schema::ws::ServerMessage;
use bakawatch_store::repos::media::LocalMediaMeta;

use super::RoomHub;
use super::rooms::SocketId;
use crate::dispatch::router::error_event;
use crate::dispatch::s2c::capabilities_event_full;
use crate::dispatch::snapshot::build_snapshot_message;
use crate::playlist::cmd::PlaylistCtx;
use crate::playlist::local;
use crate::room::store::RoomStateUpdateError;

/// The metadata a provider publishes with `local-media:ready`.
pub struct ReadyMeta {
    /// Display name (empty when the provider sent none).
    pub name: String,
    /// File size in bytes, when the provider sent one.
    pub size_bytes: Option<u64>,
    /// MIME type, when the provider sent one.
    pub content_type: Option<String>,
}

impl RoomHub {
    /// Attach a fresh viewer capability to the `session:capabilities` events of
    /// a join reply. Does nothing without a store or when minting fails.
    pub async fn attach_viewer_token(&self, room: &str, user: &str, direct: &mut [ServerMessage]) {
        let Ok(viewer_token) = issue_viewer_capability(self.store(), room, user).await else {
            return;
        };
        for event in direct {
            if let ServerMessage::SessionCapabilities(capabilities) = event {
                capabilities.payload.viewer_token = Some(viewer_token.clone());
            }
        }
    }

    /// Apply a JSON `local-media:chunk` sent by socket `sock`: deliver it to the
    /// parked read. Returns `invalid_payload` for a malformed shape, nothing
    /// otherwise. A socket that does not serve the parked read's media gets no
    /// delivery.
    #[must_use]
    pub fn accept_chunk_json(
        &self,
        sock: SocketId,
        request_id: &str,
        local_media_id: Option<&str>,
        data: Option<&str>,
        error: Option<&str>,
    ) -> Vec<ServerMessage> {
        match ChunkOutcome::try_from(ChunkMessage {
            request_id,
            local_media_id,
            data,
            error,
        }) {
            Ok(outcome) => {
                self.deliver(sock, outcome);
                Vec::new()
            }
            Err(_) => vec![error_event("invalid_payload", None)],
        }
    }
}

impl RoomHub {
    /// Apply a binary `local-media:chunk` frame sent by socket `sock`. Malformed
    /// frames are dropped silently; the provider gets no reply either way.
    pub fn accept_chunk_frame(&self, sock: SocketId, frame: &[u8]) {
        if let Ok(chunk) = IncomingChunk::try_from(frame) {
            self.deliver(sock, ChunkOutcome::Data(chunk));
        }
    }
}

impl RoomHub {
    /// Complete the parked read for `outcome` only when `sock` serves the read's
    /// media. Anything else (unknown, timed out, or another socket's media) is
    /// dropped without a reply.
    fn deliver(&self, sock: SocketId, outcome: ChunkOutcome) {
        let (request_id, result) = match outcome {
            ChunkOutcome::Data(chunk) => (chunk.request_id, Ok(chunk.bytes)),
            ChunkOutcome::ProviderError {
                request_id,
                message,
            } => (
                request_id,
                Err(bakawatch_media::local::ChunkError::Provider(message)),
            ),
        };
        let pending = self.pending_chunks();
        let Some((room, media)) = pending.target(&request_id) else {
            return;
        };
        if !self.providers().serves(&room, &media, sock) {
            return;
        }
        let _ = pending.complete(&request_id, result);
    }
}

impl RoomHub {
    /// `local-media:ready`: record the file, the provider socket, and the owner
    /// set, then flip a waiting `playlist:add:local` item to ready.
    pub async fn mark_ready(
        &self,
        room: &str,
        owner: &str,
        sock: SocketId,
        media_id: &str,
        meta: ReadyMeta,
    ) -> Vec<ServerMessage> {
        let meta = LocalMediaMeta {
            id: media_id.to_owned(),
            room_id: room.to_owned(),
            owner_user_id: owner.to_owned(),
            name: meta.name,
            // `sizeBytes` carries the file size; no wire alias remains.
            size_bytes: meta.size_bytes,
            content_type: meta.content_type,
            ready: true,
        };
        let store = self.store();
        // A socket may only provide media its own user owns: an existing record
        // under another owner refuses the announcement.
        match store.media.meta_get(media_id).await {
            Ok(Some(existing)) if existing.owner_user_id != owner => {
                return vec![error_event(UNAUTHORIZED_CODE, None)];
            }
            Ok(_) => {}
            Err(_) => return vec![error_event("internal", None)],
        }
        if store.media.meta_put(&meta).await.is_err()
            || store.media.owner_add(room, owner, media_id).await.is_err()
        {
            return vec![error_event("internal", None)];
        }
        self.providers().mark_ready(room, media_id, owner, sock);
        // local-media: a `playlist:add:local` item for this id waits `resolving` until
        // now. Flip it to `ready`, persist, and fan out `room:snapshot`. No
        // matching item (or none still resolving) means nothing to flip.
        let serve = self.serve_config();
        let ctx = PlaylistCtx {
            actor_id: (!owner.is_empty()).then_some(owner),
            now_ms: now_ms(),
            playlist_limit: serve.room_playlist_limit,
            action_log_limit: serve.room_action_log_limit,
        };
        let updated = self
            .backend()
            .update_room(room, |room_state| {
                if local::apply_local_ready(room_state, media_id, &ctx) {
                    Ok(())
                } else {
                    Err(())
                }
            })
            .await;
        match updated {
            Ok((saved, ())) => {
                self.fanout().publish(FanoutEvent::room(
                    room,
                    build_snapshot_message(&saved, serve.youtube_iframe_default),
                ));
                Vec::new()
            }
            Err(
                RoomStateUpdateError::Mutate(())
                | RoomStateUpdateError::NotFound
                | RoomStateUpdateError::Unavailable,
            ) => Vec::new(),
            Err(_) => vec![error_event("internal", None)],
        }
    }
}

impl RoomHub {
    /// `local-media:ready` with `ready: false`: unmark the socket for this media.
    /// Viewer capabilities are kept; the range route answers 410 while the owner
    /// is offline and the viewers resume once it is back.
    pub fn mark_unready(&self, room: &str, media_id: &str, sock: SocketId) {
        let _ = self.providers().mark_unready(room, media_id, sock);
    }
}

impl RoomHub {
    /// A socket closed: drop it from every media it provided, so a closed owner
    /// tab reads as offline (410) instead of timing out every block read.
    pub fn provider_socket_closed(&self, sock: SocketId) {
        let _ = self.providers().socket_gone(sock);
    }
}

impl RoomHub {
    /// `viewer:remint`: rotate the range-route capability for the sender and
    /// answer with `session:capabilities` carrying the new `viewerToken`.
    pub async fn viewer_remint(
        &self,
        room: Option<&str>,
        user: Option<&str>,
        role: Role,
    ) -> Vec<ServerMessage> {
        let (Some(room), Some(user)) = (room, user) else {
            return vec![error_event("invalid_payload", None)];
        };
        match issue_viewer_capability(self.store(), room, user).await {
            Ok(vt) => vec![capabilities_event_full(room, user, role, Some(&vt))],
            Err(_) => vec![error_event("internal", None)],
        }
    }
}
