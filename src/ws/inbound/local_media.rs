use serde_json::Value;
use tokio::sync::mpsc;

use super::super::{FanoutEvent, RoomBackend, WsState};
use super::{InboundEnvelope, SocketState, decode_envelope, send_values};
use crate::media::local::relay::{ChunkOutcome, parse_chunk_frame, parse_chunk_payload};
use crate::media::local::viewer::issue_viewer_capability;
use crate::media::local::{
    LocalMediaMeta, MediaMetaStore, abr_ready_event, apply_abr_to_meta, invalidate_room_viewers,
    parse_abr_publish,
};
use crate::realtime::dispatch::router::error_event;
use crate::realtime::dispatch::snapshot::build_snapshot_value;
use crate::realtime::gate::{self, UNAUTHORIZED_CODE};
use crate::realtime::playlist_cmd::PlaylistCtx;
use crate::realtime::playlist_local;
use crate::realtime::state::{RoomState, now_ms};
use crate::realtime::store::{RoomStateUpdateError, room_state_update};

/// Deliver a parsed chunk to its parked `local-media:read` request. Shared
/// by the JSON and binary paths so both complete a pending read the same
/// way. Late or unknown `requestId`s are dropped silently.
fn deliver_chunk_outcome(state: &WsState, outcome: ChunkOutcome) {
    match outcome {
        ChunkOutcome::Data(chunk) => {
            state
                .pending_chunks()
                .complete(&chunk.request_id, Ok(chunk.bytes));
        }
        ChunkOutcome::ProviderError {
            request_id,
            message,
        } => {
            state.pending_chunks().complete(
                &request_id,
                Err(crate::media::local::ChunkError::Provider(message)),
            );
        }
    }
}

/// Run a C2S `local-media:chunk` (L01): route the provider's answer to the
/// parked `local-media:read` request. Late or unknown `requestId`s are
/// dropped silently; the provider gets no reply either way.
pub(super) async fn handle_local_chunk(
    state: &WsState,
    out_tx: &mpsc::Sender<axum::extract::ws::Message>,
    sock: &mut SocketState,
    envelope: &InboundEnvelope,
) -> bool {
    if !gate::authorize(sock.session_kind, sock.role, "local-media:chunk") {
        return send_values(out_tx, &[error_event(UNAUTHORIZED_CODE, None)]).await;
    }
    // Decode through the C2S struct: a shape violation nacks
    // `invalid_payload`, like the old field reads did.
    let msg: crate::ws::schema::c2s_media::LocalMediaChunkMessage = match decode_envelope(envelope)
    {
        Ok(msg) => msg,
        Err(_) => {
            return send_values(out_tx, &[error_event("invalid_payload", None)]).await;
        }
    };
    match parse_chunk_payload(&msg) {
        Ok(outcome) => deliver_chunk_outcome(state, outcome),
        Err(_) => {
            return send_values(out_tx, &[error_event("invalid_payload", None)]).await;
        }
    }
    true
}

/// Run a binary-frame `local-media:chunk` (G03 fast path): parse the frame
/// with [`parse_chunk_frame`] and deliver it through [`deliver_chunk_outcome`],
/// the same function the JSON handler uses. Malformed frames are dropped
/// (documented in [`crate::media::local::relay`]); the provider gets no reply.
pub(crate) async fn handle_binary_chunk(
    state: &WsState,
    out_tx: &mpsc::Sender<axum::extract::ws::Message>,
    sock: &mut SocketState,
    frame: &[u8],
) -> bool {
    if !gate::authorize(sock.session_kind, sock.role, "local-media:chunk") {
        return send_values(out_tx, &[error_event(UNAUTHORIZED_CODE, None)]).await;
    }
    if let Ok(chunk) = parse_chunk_frame(frame) {
        deliver_chunk_outcome(state, ChunkOutcome::Data(chunk));
    }
    true
}

/// Run a C2S `local-media:ready` (L01): publish the relay meta, record the
/// provider socket, and track the owner set. `ready: false` unmarks the
/// socket and invalidates the room's viewers at zero presence.
pub(super) async fn handle_local_ready(
    state: &WsState,
    out_tx: &mpsc::Sender<axum::extract::ws::Message>,
    sock: &mut SocketState,
    envelope: &InboundEnvelope,
) -> bool {
    if !gate::authorize(sock.session_kind, sock.role, "local-media:ready") {
        return send_values(out_tx, &[error_event(UNAUTHORIZED_CODE, None)]).await;
    }
    // Decode through the C2S struct: a shape violation nacks
    // `invalid_payload`, like the old field reads did.
    let msg: crate::ws::schema::c2s_media::LocalMediaReadyMessage = match decode_envelope(envelope)
    {
        Ok(msg) => msg,
        Err(_) => {
            return send_values(out_tx, &[error_event("invalid_payload", None)]).await;
        }
    };
    let media_id = msg.local_media_id.trim().to_owned();
    if media_id.is_empty() {
        return send_values(out_tx, &[error_event("invalid_payload", None)]).await;
    }
    let room = super::room_for_envelope(sock, envelope);
    let (Some(room), Some(owner)) = (room, sock.user_id.clone()) else {
        return send_values(out_tx, &[error_event("invalid_payload", None)]).await;
    };
    let ready = msg.ready.unwrap_or(true);
    if !ready {
        if state.providers().mark_unready(&room, &media_id, sock.id)
            && let Some(store) = state.store()
            && let Err(err) = invalidate_room_viewers(store, &room).await
        {
            tracing::warn!(room = %crate::telemetry::redact("room", &room), %err, "local-media: viewer invalidation failed");
        }
        return true;
    }
    let meta = LocalMediaMeta {
        id: media_id.clone(),
        room_id: room.clone(),
        owner_user_id: owner.clone(),
        name: msg.name.unwrap_or_default(),
        // The old handler preferred the `size` alias over `sizeBytes`; the
        // struct keeps both so the preference stays byte-identical.
        size_bytes: msg.size_alias.or(msg.size_bytes),
        content_type: msg.content_type,
        ready: true,
        abr: None,
    };
    if let Some(store) = state.store()
        && (store.meta_put(&meta).await.is_err()
            || store.owner_add(&room, &owner, &media_id).await.is_err())
    {
        return send_values(out_tx, &[error_event("internal", None)]).await;
    }
    state
        .providers()
        .mark_ready(&room, &media_id, &owner, sock.id);
    // G04: a `playlist:add:local` item for this id waits `resolving` until
    // now. Flip it to `ready`, persist, and fan out `room:snapshot`. No
    // matching item (or none still resolving) means nothing to flip.
    let serve = state.serve_config();
    let ctx = PlaylistCtx {
        actor_id: (!owner.is_empty()).then_some(owner.as_str()),
        now_ms: now_ms(),
        playlist_limit: serve.room_playlist_limit,
        action_log_limit: serve.room_action_log_limit,
    };
    match state.backend() {
        RoomBackend::Fake(fake) => {
            let mut guard = fake.lock().await;
            if let Some(room_state) = guard.rooms.get_mut(&room)
                && playlist_local::apply_local_ready(room_state, &media_id, &ctx)
            {
                state.fanout().publish(FanoutEvent::room(
                    &room,
                    build_snapshot_value(room_state, serve.youtube_iframe_default),
                ));
                guard.commit_fake_write(&room);
            }
        }
        RoomBackend::Live(store) => match store.get_room_state(&room).await {
            Ok(Some(mut room_state)) => {
                if playlist_local::apply_local_ready(&mut room_state, &media_id, &ctx) {
                    if store.put_room_state(&room_state).await.is_err() {
                        return send_values(out_tx, &[error_event("internal", None)]).await;
                    }
                    state.fanout().publish(FanoutEvent::room(
                        &room,
                        build_snapshot_value(&room_state, serve.youtube_iframe_default),
                    ));
                }
            }
            Ok(None) => {}
            Err(_) => return send_values(out_tx, &[error_event("internal", None)]).await,
        },
        RoomBackend::Disabled => {}
    }
    true
}

/// Restamp the parent's playlist item to the HLS master path after an ABR
/// publish: [`playlist_local::apply_local_ready`] stamped the single-file
/// range path, but ABR playback serves the master at
/// `/api/media/local/{id}/hls`. Only item(s) carrying this parent id move;
/// the single-file path stays for everything else.
fn restamp_abr_playable(state: &mut RoomState, parent_id: &str) {
    let hls = format!("/api/media/local/{parent_id}/hls");
    for item in state.playlist.iter_mut().filter(|item| {
        item.source_kind == "local_file"
            && item.extra.get("localMediaId").and_then(Value::as_str) == Some(parent_id)
    }) {
        item.playable_url = hls.clone();
    }
}

/// Run a C2S `local-media:abr:publish` (L03): validate 1..=8 renditions,
/// store the ABR record on the parent meta (the sender must be the file
/// owner: the stored meta or the provider table must name them), restamp the
/// parent playlist item to the HLS master path, bump the room's structural
/// revision, fan out `room:snapshot`, and reply with `local-media:ready`
/// for the parent.
pub(super) async fn handle_abr_publish(
    state: &WsState,
    out_tx: &mpsc::Sender<axum::extract::ws::Message>,
    sock: &mut SocketState,
    envelope: &InboundEnvelope,
) -> bool {
    if !gate::authorize(sock.session_kind, sock.role, "local-media:abr:publish") {
        return send_values(out_tx, &[error_event(UNAUTHORIZED_CODE, None)]).await;
    }
    // Decode through the C2S struct, then validate the rendition bounds.
    // A shape or bound violation nacks `invalid_payload` like before.
    let msg: crate::ws::schema::c2s_media::AbrPublishMessage = match decode_envelope(envelope) {
        Ok(msg) => msg,
        Err(_) => return send_values(out_tx, &[error_event("invalid_payload", None)]).await,
    };
    let publish = match parse_abr_publish(&msg) {
        Ok(publish) => publish,
        Err(_) => return send_values(out_tx, &[error_event("invalid_payload", None)]).await,
    };
    let room = envelope
        .fields
        .get("roomId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| sock.rooms.iter().next().cloned());
    let (Some(room), Some(owner)) = (room, sock.user_id.clone()) else {
        return send_values(out_tx, &[error_event("invalid_payload", None)]).await;
    };
    let mut stored = None;
    if let Some(store) = state.store() {
        match store.meta_get(&publish.parent_id).await {
            Ok(meta) => stored = meta,
            Err(_) => return send_values(out_tx, &[error_event("internal", None)]).await,
        }
    }
    if let Some(meta) = &stored
        && meta.room_id != room
    {
        return send_values(out_tx, &[error_event("invalid_payload", None)]).await;
    }
    let owns = stored
        .as_ref()
        .is_some_and(|meta| meta.owner_user_id == owner)
        || state
            .providers()
            .owner_of(&room, &publish.parent_id)
            .as_deref()
            == Some(owner.as_str());
    if !owns {
        return send_values(out_tx, &[error_event(UNAUTHORIZED_CODE, None)]).await;
    }
    // Persist the ABR record on the parent meta. The Fake backend has no
    // meta store (same deviation as `local-media:ready`, which only tracks
    // presence there); the revision bump and snapshot below run on both.
    if let Some(store) = state.store() {
        let mut meta = stored.unwrap_or(LocalMediaMeta {
            id: publish.parent_id.clone(),
            room_id: room.clone(),
            owner_user_id: owner.clone(),
            name: String::new(),
            size_bytes: None,
            content_type: None,
            ready: true,
            abr: None,
        });
        apply_abr_to_meta(&mut meta, &publish);
        if store.meta_put(&meta).await.is_err() {
            return send_values(out_tx, &[error_event("internal", None)]).await;
        }
    }
    let now = now_ms();
    let youtube_iframe_default = state.serve_config().youtube_iframe_default;
    match state.backend() {
        RoomBackend::Fake(fake) => {
            let mut guard = fake.lock().await;
            let Some(room_state) = guard.rooms.get_mut(&room) else {
                return send_values(out_tx, &[error_event("room_not_found", None)]).await;
            };
            room_state.structural_revision = room_state.structural_revision.saturating_add(1);
            room_state.updated_at = now;
            restamp_abr_playable(room_state, &publish.parent_id);
            state.fanout().publish(FanoutEvent::room(
                &room,
                build_snapshot_value(room_state, youtube_iframe_default),
            ));
            guard.commit_fake_write(&room);
        }
        RoomBackend::Live(store) => {
            let parent_id = publish.parent_id.clone();
            match room_state_update(store, &room, |room_state| {
                room_state.structural_revision = room_state.structural_revision.saturating_add(1);
                room_state.updated_at = now;
                restamp_abr_playable(room_state, &parent_id);
                Ok::<(), std::convert::Infallible>(())
            })
            .await
            {
                Ok((saved, ())) => {
                    state.fanout().publish(FanoutEvent::room(
                        &room,
                        build_snapshot_value(&saved, youtube_iframe_default),
                    ));
                }
                Err(RoomStateUpdateError::NotFound) => {
                    return send_values(out_tx, &[error_event("room_not_found", None)]).await;
                }
                Err(_) => return send_values(out_tx, &[error_event("internal", None)]).await,
            }
        }
        RoomBackend::Disabled => {
            return send_values(out_tx, &[error_event("internal", None)]).await;
        }
    }
    send_values(out_tx, &[abr_ready_event(&room, &publish.parent_id)]).await
}

/// Run a C2S `viewer:remint` (L01): rotate the range-route capability for the
/// sender's identity and answer with `session:capabilities` + `viewerToken`.
/// The message carries no fields; decoding through the C2S struct keeps the
/// shape contract explicit.
pub(super) async fn handle_viewer_remint(
    state: &WsState,
    out_tx: &mpsc::Sender<axum::extract::ws::Message>,
    sock: &mut SocketState,
    envelope: &InboundEnvelope,
) -> bool {
    let _: crate::ws::schema::c2s_media::ViewerRemintMessage = match decode_envelope(envelope) {
        Ok(msg) => msg,
        Err(_) => return send_values(out_tx, &[error_event("invalid_payload", None)]).await,
    };
    let payload = envelope.payload();
    let room = payload
        .get("roomId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| sock.rooms.iter().next().cloned());
    let (Some(room), Some(user), Some(store)) = (room, sock.user_id.clone(), state.store()) else {
        return send_values(out_tx, &[error_event("invalid_payload", None)]).await;
    };
    match issue_viewer_capability(store, &room, &user).await {
        Ok(vt) => {
            let event = crate::realtime::dispatch::s2c::capabilities_event_full(
                &room,
                &user,
                sock.role,
                Some(&vt),
            );
            send_values(out_tx, &[event]).await
        }
        Err(_) => send_values(out_tx, &[error_event("internal", None)]).await,
    }
}
