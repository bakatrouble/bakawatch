use serde_json::Value;
use tokio::sync::mpsc;

use super::super::{FanoutEvent, RoomBackend, WsState};
use super::{InboundEnvelope, SocketState, send_values};
use crate::media::proxy::SystemDns;
use crate::media::ytdlp::{YtDlp, YtDlpConfig};
use crate::realtime::dispatch::router::error_event;
use crate::realtime::dispatch::snapshot::build_snapshot_value;
use crate::realtime::gate::{UNAUTHORIZED_CODE, authorize_advance, can_mutate};
use crate::realtime::playlist_cmd::PlaylistCtx;
use crate::realtime::playlist_import;
use crate::realtime::playlist_live;
use crate::realtime::playlist_preview;
use crate::realtime::state::now_ms;
use crate::ws::schema::c2s_playlist::{PlaylistCommand, decode_playlist_command};

/// Run a `playlist:*` command (T12): apply the pure op on either backend,
/// persist, and fan out `room:snapshot`. The gate and rate limits already ran
/// in [`Router::route`], except `playlist:advance`'s reason check, which runs
/// here ([`authorize_advance`](crate::realtime::gate::authorize_advance))
/// because the router cannot see the payload. `room:error` answers the
/// sender only; snapshots fan out to the room. On the Fake backend the resolver never runs, so add/retry
/// leave the item `resolving` (op-level tests cover the resolver run).
pub(super) async fn handle_playlist(
    state: &WsState,
    out_tx: &mpsc::Sender<axum::extract::ws::Message>,
    sock: &mut SocketState,
    envelope: &InboundEnvelope,
) -> bool {
    let room = envelope
        .fields
        .get("roomId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| sock.rooms.iter().next().cloned());
    let Some(room) = room else {
        return send_values(out_tx, &[error_event("invalid_payload", None)]).await;
    };
    let actor = sock.user_id.clone().unwrap_or_default();
    let actor_opt = (!actor.is_empty()).then_some(actor.as_str());
    let now = now_ms();
    let serve = state.serve_config();
    // Decode through the `ws::schema` structs: a shape violation nacks
    // `invalid_payload` through the op error, like the earlier reads did.
    let wire = envelope.wire_value();
    let cmd = match decode_playlist_command(&envelope.msg_type, &wire) {
        Ok(cmd) => cmd,
        Err(_) => {
            return send_values(
                out_tx,
                &[crate::realtime::playlist_cmd::PlaylistCmdError::BadPayload.event()],
            )
            .await;
        }
    };
    // `playlist:advance` is reason-gated, not role-gated (SYNC-144/146):
    // `skip` needs the mutation permission, `ended` passes this coarse gate
    // for every role so each viewer's player can report end-of-media — the
    // op itself then enforces the SYNC-151 rule (projection at the known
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
    // `skip` and for uncorroborated `ended` reports (SYNC-151). Threaded
    // into both backends so Fake and Live reject identically.
    let can_mutate = can_mutate(sock.session_kind, sock.role);
    match state.backend() {
        RoomBackend::Fake(fake) => {
            let ctx = PlaylistCtx {
                actor_id: actor_opt,
                now_ms: now,
                playlist_limit: serve.room_playlist_limit,
                action_log_limit: serve.room_action_log_limit,
            };
            let allow = playlist_live::allowlist(serve);
            let mut guard = fake.lock().await;
            let Some(room_state) = guard.rooms.get_mut(&room) else {
                return send_values(out_tx, &[error_event("room_not_found", None)]).await;
            };
            match playlist_live::apply_sync_op(
                room_state, &cmd, &ctx, &SystemDns, &allow, can_mutate,
            ) {
                Ok(_) => {
                    tracing::debug!(msg_type = %envelope.msg_type, room = %crate::telemetry::redact("roomId", &room), revision = room_state.revision, "playlist command");
                    state.fanout().publish(FanoutEvent::room(
                        &room,
                        build_snapshot_value(room_state, serve.youtube_iframe_default),
                    ));
                    guard.commit_fake_write(&room);
                    true
                }
                Err(e) => send_values(out_tx, &[e.event()]).await,
            }
        }
        RoomBackend::Live(store) => {
            // SYNC-148: the sync mutation fans out first so the new row (status
            // `resolving`, URL as name) appears before metadata finishes; the
            // resolve follow-up fans out the same id updated (ready) or
            // errored. `publish` is a non-blocking broadcast, so viewers see
            // the resolving row while this task still awaits the resolver.
            let (room_state, outcome) = match playlist_live::begin_playlist_live(
                store, serve, &cmd, &room, actor_opt, now, can_mutate,
            )
            .await
            {
                Ok(ok) => ok,
                Err(event) => return send_values(out_tx, &[event]).await,
            };
            state.fanout().publish(FanoutEvent::room(
                &room,
                build_snapshot_value(&room_state, serve.youtube_iframe_default),
            ));
            let (final_events, duration_job, thumbnail_job) = match outcome {
                playlist_live::SyncOutcome::Done => (vec![], None, None),
                playlist_live::SyncOutcome::Resolve { item_id, .. } => {
                    playlist_live::finish_playlist_resolve(store, serve, &room, actor_opt, &item_id)
                        .await
                }
            };
            // A finished resolve may want a duration probe (SYNC-152) and/or
            // a server frame (SYNC-147): both run in the background and fan
            // out each stamped snapshot when it lands, the same way playlist
            // mutations fan out. The probe runs first so the thumbnail's
            // frame offset can use the probed duration; a failed probe falls
            // back to the thumbnail job derived at resolve time.
            if duration_job.is_some() || thumbnail_job.is_some() {
                let fanout = state.fanout().clone();
                let store = store.clone();
                let serve = serve.clone();
                let room = room.clone();
                tokio::spawn(async move {
                    let mut thumbnail_job = thumbnail_job;
                    if let Some(duration_job) = duration_job {
                        let item_id = duration_job.item_id.clone();
                        let room_id = duration_job.room_id.clone();
                        if let Some(saved) = crate::realtime::playlist_duration::run_duration_job(
                            &store,
                            &serve,
                            &duration_job,
                        )
                        .await
                        {
                            fanout.publish(FanoutEvent::room(
                                &room,
                                build_snapshot_value(&saved, serve.youtube_iframe_default),
                            ));
                            thumbnail_job = crate::realtime::playlist_thumbnail::thumbnail_job_for(
                                &saved, &room_id, &item_id,
                            );
                        }
                    }
                    if let Some(job) = thumbnail_job
                        && let Some(saved) = crate::realtime::playlist_thumbnail::run_thumbnail_job(
                            &store, &serve, &job,
                        )
                        .await
                    {
                        fanout.publish(FanoutEvent::room(
                            &room,
                            build_snapshot_value(&saved, serve.youtube_iframe_default),
                        ));
                    }
                });
            }
            let mut direct = Vec::new();
            for event in final_events {
                if event["type"].as_str() == Some("room:error") {
                    direct.push(event);
                } else {
                    state.fanout().publish(FanoutEvent::room(&room, event));
                }
            }
            if direct.is_empty() {
                true
            } else {
                send_values(out_tx, &direct).await
            }
        }
        RoomBackend::Disabled => send_values(out_tx, &[error_event("internal", None)]).await,
    }
}

/// Run a `playlist:preview` (T23): SSRF-gated flat enumeration, capped at
/// `PLAYLIST_IMPORT_MAX_ITEMS`, stored under `playlist:preview:{previewId}`
/// (TTL 900 s, bound to the room and the caller), answered with
/// `playlist:preview:result` on the sender's socket. The gate and the
/// 30/min bucket already ran in [`Router::route`].
#[allow(clippy::too_many_lines)]
pub(super) async fn handle_playlist_preview(
    state: &WsState,
    out_tx: &mpsc::Sender<axum::extract::ws::Message>,
    sock: &mut SocketState,
    envelope: &InboundEnvelope,
) -> bool {
    let payload = envelope.payload();
    let room = payload
        .get("roomId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| sock.rooms.iter().next().cloned());
    let Some(room) = room else {
        return send_values(out_tx, &[error_event("invalid_payload", None)]).await;
    };
    // Decode through the C2S struct: a shape violation nacks
    // `invalid_payload`, like the earlier `url` read did (missing or
    // non-string urls fell through to the same code).
    let msg: crate::ws::schema::c2s_playlist_ingest::PlaylistPreviewMessage =
        match super::decode_envelope(envelope) {
            Ok(msg) => msg,
            Err(_) => return send_values(out_tx, &[error_event("invalid_payload", None)]).await,
        };
    let url = msg.url.clone();
    let serve = state.serve_config();
    let allow = playlist_live::allowlist(serve);
    let url = match playlist_preview::validate_preview_url(&url, &SystemDns, &allow) {
        Ok(valid) => valid.to_string(),
        Err(err) => return send_values(out_tx, &[err.event()]).await,
    };
    let existing: Vec<String> = match state.backend() {
        RoomBackend::Fake(fake) => {
            let guard = fake.lock().await;
            let Some(room_state) = guard.rooms.get(&room) else {
                return send_values(out_tx, &[error_event("room_not_found", None)]).await;
            };
            room_state
                .playlist
                .iter()
                .map(|item| item.source_url.clone())
                .collect()
        }
        RoomBackend::Live(store) => match store.get_room_state(&room).await {
            Ok(Some(room_state)) => room_state
                .playlist
                .iter()
                .map(|item| item.source_url.clone())
                .collect(),
            Ok(None) => {
                return send_values(out_tx, &[error_event("room_not_found", None)]).await;
            }
            Err(_) => return send_values(out_tx, &[error_event("internal", None)]).await,
        },
        RoomBackend::Disabled => {
            return send_values(out_tx, &[error_event("internal", None)]).await;
        }
    };
    let ytdlp = match YtDlp::build(&YtDlpConfig::from_serve(serve)).await {
        Ok(ytdlp) => ytdlp,
        Err(_) => return send_values(out_tx, &[error_event("internal", None)]).await,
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

/// Run a `playlist:import` (T24): load the preview by id (missing or
/// expired gives `room:error` / `preview_not_found`), check the room and
/// caller binding (`unauthorized`, revealing nothing), then add or report
/// each entry on its own with no resolver run. The
/// `playlist:import:result` answers the sender's socket only; `room:snapshot`
/// fans out to the room. The gate already ran in [`Router::route`].
#[allow(clippy::too_many_lines)]
pub(super) async fn handle_playlist_import(
    state: &WsState,
    out_tx: &mpsc::Sender<axum::extract::ws::Message>,
    sock: &mut SocketState,
    envelope: &InboundEnvelope,
) -> bool {
    let payload = envelope.payload();
    let room = payload
        .get("roomId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| sock.rooms.iter().next().cloned());
    let Some(room) = room else {
        return send_values(out_tx, &[error_event("invalid_payload", None)]).await;
    };
    let Some((preview_id, entry_ids)) = playlist_import::parse_import_payload_value(&payload)
    else {
        return send_values(out_tx, &[playlist_import::invalid_payload_event()]).await;
    };
    let caller = sock.user_id.clone().unwrap_or_default();
    let serve = state.serve_config();
    let allow = playlist_live::allowlist(serve);
    let now = now_ms();
    let actor_opt = (!caller.is_empty()).then_some(caller.as_str());
    match state.backend() {
        RoomBackend::Fake(_) => {
            // The Fake backend has no preview store; like the preview path
            // it fails closed here. Unit and integration coverage lives on
            // the pure import core (`import_entries`).
            send_values(out_tx, &[error_event("internal", None)]).await
        }
        RoomBackend::Live(store) => {
            let record = match playlist_preview::load_preview(store, &preview_id).await {
                Ok(Some(record)) => record,
                Ok(None) => {
                    return send_values(out_tx, &[playlist_import::preview_not_found_event()])
                        .await;
                }
                Err(_) => return send_values(out_tx, &[error_event("internal", None)]).await,
            };
            if let Err(event) = playlist_import::authorize_import(&record, &room, &caller) {
                return send_values(out_tx, &[event]).await;
            }
            let mut room_state = match store.get_room_state(&room).await {
                Ok(Some(saved)) => saved,
                Ok(None) => {
                    return send_values(out_tx, &[error_event("room_not_found", None)]).await;
                }
                Err(_) => return send_values(out_tx, &[error_event("internal", None)]).await,
            };
            let ctx = PlaylistCtx {
                actor_id: actor_opt,
                now_ms: now,
                playlist_limit: serve.room_playlist_limit,
                action_log_limit: serve.room_action_log_limit,
            };
            let outcome = playlist_import::import_entries(
                &mut room_state,
                &record,
                &entry_ids,
                &ctx,
                &SystemDns,
                &allow,
            );
            if store.put_room_state(&room_state).await.is_err() {
                return send_values(out_tx, &[error_event("internal", None)]).await;
            }
            if !send_values(out_tx, &[playlist_import::import_result_event(&outcome)]).await {
                return false;
            }
            state.fanout().publish(FanoutEvent::room(
                &room,
                build_snapshot_value(&room_state, serve.youtube_iframe_default),
            ));
            true
        }
        RoomBackend::Disabled => send_values(out_tx, &[error_event("internal", None)]).await,
    }
}
