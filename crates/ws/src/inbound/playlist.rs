use tokio::sync::mpsc;

use super::{SocketState, send_values};
use crate::WsState;
use crate::schema::ClientMessage;
use crate::schema::c2s_playlist::PlaylistCommand;
use crate::schema::c2s_playlist_cmd::command_from_message;
use crate::schema::c2s_playlist_ingest::PlaylistPreviewMessage;
use bakasync_domain::state::now_ms;
use bakasync_media::proxy::SystemDns;
use bakasync_media::ytdlp::YtDlp;
use bakasync_realtime::dispatch::router::error_event;
use bakasync_realtime::gate::{UNAUTHORIZED_CODE, authorize_advance, can_mutate};
use bakasync_realtime::playlist_live;
use bakasync_realtime::playlist_preview;

/// Run a `playlist:*` command (T12): apply the pure op on either backend,
/// persist, and fan out `room:snapshot`. The gate and rate limits already ran
/// in [`Router::route`], except `playlist:advance`'s reason check, which runs
/// here ([`authorize_advance`](bakasync_realtime::gate::authorize_advance))
/// because the router cannot see the payload. `room:error` answers the
/// sender only; snapshots fan out to the room. On the Fake backend the resolver never runs, so add/retry
/// leave the item `resolving` (op-level tests cover the resolver run).
#[allow(clippy::too_many_lines)] // command dispatch shares socket/outcome plumbing; splitting scatters the op table.
pub(crate) async fn handle_playlist(
    state: &WsState,
    out_tx: &mpsc::Sender<axum::extract::ws::Message>,
    sock: &mut SocketState,
    msg: &ClientMessage,
) -> bool {
    let room = msg
        .room_slug()
        .or_else(|| sock.rooms.iter().next().cloned());
    let Some(room) = room else {
        return send_values(out_tx, &[error_event("invalid_payload", None)]).await;
    };
    let actor = sock.user_id.clone().unwrap_or_default();
    let actor_opt = (!actor.is_empty()).then_some(actor.as_str());
    let now = now_ms();
    let serve = state.serve_config();
    // The message already parsed once at the transport; building the
    // command from the typed variant keeps the `invalid_payload` nack for
    // malformed reads.
    let Ok(cmd) = command_from_message(msg) else {
        return send_values(
            out_tx,
            &[bakasync_realtime::playlist_cmd::PlaylistCmdError::BadPayload.event()],
        )
        .await;
    };
    // `playlist:advance` is reason-gated, not role-gated:
    // `skip` needs the mutation permission, `ended` passes this coarse gate
    // for every role so each viewer's player can report end-of-media — the
    // op itself then enforces the projection rule (projection at the known
    // duration, or the mutation permission when the duration is unknown)
    // and nacks with the same `unauthorized` code. Unknown reasons never
    // reach the gate: the struct decode above already rejected them with
    // `invalid_payload`, like the earlier op check did. This check sits before
    // both backends: the single choke point.
    if let PlaylistCommand::Advance(msg) = &cmd
        && !authorize_advance(sock.role, msg.reason.as_str())
    {
        return send_values(out_tx, &[error_event(UNAUTHORIZED_CODE, None)]).await;
    }
    // The sender's mutation permission, enforced by the advance op for
    // `skip` and for uncorroborated `ended` reports. Threaded
    // into both backends so Fake and Live reject identically.
    let can_mutate = can_mutate(sock.session_kind, sock.role);
    let direct = bakasync_realtime::hub::playlist::run_playlist_command(
        state, serve, &cmd, &room, actor_opt, now, can_mutate,
    )
    .await;
    if direct.is_empty() {
        true
    } else {
        send_values(out_tx, &direct).await
    }
}

/// Run a `playlist:preview` (T23): SSRF-gated flat enumeration, capped at
/// `PLAYLIST_IMPORT_MAX_ITEMS`, stored under `playlist:preview:{previewId}`
/// (TTL 900 s, bound to the room and the caller), answered with
/// `playlist:preview:result` on the sender's socket. The gate and the
/// 30/min bucket already ran in [`Router::route`].
#[allow(clippy::too_many_lines)]
pub(crate) async fn handle_playlist_preview(
    state: &WsState,
    out_tx: &mpsc::Sender<axum::extract::ws::Message>,
    sock: &mut SocketState,
    msg: &PlaylistPreviewMessage,
) -> bool {
    let room = msg
        .envelope
        .room_slug()
        .or_else(|| sock.rooms.iter().next().cloned());
    let Some(room) = room else {
        return send_values(out_tx, &[error_event("invalid_payload", None)]).await;
    };
    // The message already parsed once at the transport; a shape violation
    // nacks `invalid_payload` there, like the earlier `url` read did
    // (missing or non-string urls fell through to the same code).
    let url = msg.url.clone();
    let serve = state.serve_config();
    let allow = playlist_live::allowlist(serve);
    let url = match playlist_preview::validate_preview_url(&url, &SystemDns, &allow) {
        Ok(valid) => valid.to_string(),
        Err(err) => return send_values(out_tx, &[err.event()]).await,
    };
    let existing: Vec<String> = match state.backend().load_room(&room).await {
        Ok(Some(room_state)) => room_state
            .playlist
            .iter()
            .map(|item| item.source_url.clone())
            .collect(),
        Ok(None) => {
            return send_values(out_tx, &[error_event("room_not_found", None)]).await;
        }
        Err(_) => return send_values(out_tx, &[error_event("internal", None)]).await,
    };
    let Ok(ytdlp) = YtDlp::build(&serve.ytdlp).await else {
        return send_values(out_tx, &[error_event("internal", None)]).await;
    };
    let raw = match playlist_preview::fetch_flat_entries(&ytdlp, &url).await {
        Ok(raw) => raw,
        Err(err) => {
            return send_values(out_tx, &[playlist_preview::fetch_error_event(&err)]).await;
        }
    };
    let cap = usize::try_from(serve.playlist_import_max_items).unwrap_or(usize::MAX);
    let (entries, truncated) = playlist_preview::build_preview_entries(&raw, &existing, cap);
    let record = playlist_preview::PreviewRecord {
        preview_id: playlist_preview::new_preview_id(),
        room_id: room,
        caller_id: sock.user_id.clone().unwrap_or_default(),
        entries,
        truncated,
    };
    let Some(store) = state.store() else {
        return send_values(out_tx, &[error_event("internal", None)]).await;
    };
    match playlist_preview::save_preview(store, &record).await {
        Ok(()) => send_values(out_tx, &[playlist_preview::preview_result_event(&record)]).await,
        Err(_) => send_values(out_tx, &[error_event("internal", None)]).await,
    }
}
