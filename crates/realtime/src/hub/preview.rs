//! `playlist:preview` on the hub: validate the URL, enumerate the playlist
//! (yt-dlp, or the Jellyfin API for a configured series or season link),
//! and store the preview record on the live store.

use bakawatch_egress::dns::SystemDns;
use bakawatch_egress::guard::AllowList;
use bakawatch_media::resolve::jellyfin;
use bakawatch_media::ytdlp::YtDlp;

use super::RoomHub;
use crate::config::WsConfig;
use crate::dispatch::router::error_event;
use crate::playlist::preview::{self, RawEntry};
use crate::playlist::preview_jellyfin;
use bakawatch_schema::room::rules::state::now_ms;
use bakawatch_schema::shared::playlist::PreviewRecord;
use bakawatch_schema::ws::ServerMessage;

impl RoomHub {
    /// Run one preview for `room` and return the events for the sender's socket.
    ///
    /// `caller_id` is the account uid or anonymous user id of the sender.
    pub async fn run_preview(
        &self,
        serve: &WsConfig,
        room: &str,
        caller_id: &str,
        url: &str,
    ) -> Vec<ServerMessage> {
        let allow = AllowList::from(serve);
        // A Jellyfin link is checked, enumerated and stored as its key-free item
        // page link; a keyed link in another shape never gets this far.
        let url = match preview::normalize_preview_input(url, &serve.jellyfin) {
            Ok(url) => url,
            Err(err) => return vec![err.event()],
        };
        let url = match preview::validate_preview_url(&url, &SystemDns, &allow) {
            Ok(valid) => valid.to_string(),
            Err(err) => return vec![err.event()],
        };
        let existing: Vec<String> = match self.backend().load_room(room).await {
            Ok(Some(room_state)) => preview::canonical_existing(
                room_state
                    .playlist
                    .iter()
                    .map(|item| item.source_url.clone())
                    .collect(),
                &serve.jellyfin,
            ),
            Ok(None) => return vec![error_event("room_not_found", None)],
            Err(_) => return vec![error_event("internal", None)],
        };
        let raw = match serve.fetch_raw(&url).await {
            Ok(raw) => raw,
            Err(event) => return vec![*event],
        };
        let cap = usize::try_from(serve.playlist_import_max_items).unwrap_or(usize::MAX);
        let (mut entries, truncated) = preview::build_preview_entries(&raw, &existing, cap);
        let store = self.store();
        preview_jellyfin::mint_thumbnails(
            store,
            &SystemDns,
            &allow,
            room,
            &raw,
            &mut entries,
            u64::try_from(now_ms()).unwrap_or(0),
        )
        .await;
        let record = PreviewRecord {
            preview_id: preview::new_preview_id(),
            room_id: room.to_owned(),
            caller_id: caller_id.to_owned(),
            entries,
            truncated,
            total_count: raw.len(),
        };
        match preview::save_preview(store, &record).await {
            Ok(()) => vec![preview::preview_result_event(&record)],
            Err(_) => vec![error_event("internal", None)],
        }
    }
}

impl WsConfig {
    /// Enumerate `url`: a configured Jellyfin link through the API, anything
    /// else through yt-dlp. The error is the `room:error` event to send.
    async fn fetch_raw(&self, url: &str) -> Result<Vec<RawEntry>, Box<ServerMessage>> {
        if let Some(link) = jellyfin::classify(url, &self.jellyfin) {
            return match preview_jellyfin::collection_raw_entries(&link).await {
                Ok(raw) => Ok(raw),
                Err(err) => Err(Box::new(err.event())),
            };
        }
        let Ok(ytdlp) = YtDlp::build(&self.ytdlp).await else {
            return Err(Box::new(error_event("internal", None)));
        };
        preview::fetch_flat_entries(&ytdlp, url)
            .await
            .map_err(|err| Box::new(preview::PreviewError::from(&err).event()))
    }
}
