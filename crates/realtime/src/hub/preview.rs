//! `playlist:preview` on the hub: validate the URL, enumerate the playlist
//! with yt-dlp, and store the preview record on the live store.

use serde_json::Value;

use bakasync_media::proxy::SystemDns;
use bakasync_media::ytdlp::YtDlp;

use super::RoomHub;
use crate::config::WsConfig;
use crate::dispatch::router::error_event;
use crate::playlist_live;
use crate::playlist_preview::{self, PreviewRecord};

/// Run one preview for `room` and return the events for the sender's socket.
///
/// `caller_id` is the account uid or anonymous user id of the sender.
pub async fn run_preview(
    hub: &RoomHub,
    serve: &WsConfig,
    room: &str,
    caller_id: &str,
    url: &str,
) -> Vec<Value> {
    let allow = playlist_live::allowlist(serve);
    let url = match playlist_preview::validate_preview_url(url, &SystemDns, &allow) {
        Ok(valid) => valid.to_string(),
        Err(err) => return vec![err.event()],
    };
    let existing: Vec<String> = match hub.backend().load_room(room).await {
        Ok(Some(room_state)) => room_state
            .playlist
            .iter()
            .map(|item| item.source_url.clone())
            .collect(),
        Ok(None) => return vec![error_event("room_not_found", None)],
        Err(_) => return vec![error_event("internal", None)],
    };
    let Ok(ytdlp) = YtDlp::build(&serve.ytdlp).await else {
        return vec![error_event("internal", None)];
    };
    let raw = match playlist_preview::fetch_flat_entries(&ytdlp, &url).await {
        Ok(raw) => raw,
        Err(err) => return vec![playlist_preview::fetch_error_event(&err)],
    };
    let cap = usize::try_from(serve.playlist_import_max_items).unwrap_or(usize::MAX);
    let (entries, truncated) = playlist_preview::build_preview_entries(&raw, &existing, cap);
    let record = PreviewRecord {
        preview_id: playlist_preview::new_preview_id(),
        room_id: room.to_owned(),
        caller_id: caller_id.to_owned(),
        entries,
        truncated,
    };
    let Some(store) = hub.store() else {
        return vec![error_event("internal", None)];
    };
    match playlist_preview::save_preview(store, &record).await {
        Ok(()) => vec![playlist_preview::preview_result_event(&record)],
        Err(_) => vec![error_event("internal", None)],
    }
}
