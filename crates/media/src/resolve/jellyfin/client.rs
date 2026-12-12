//! Jellyfin item fetch and the single-item relay plan.
//!
//! The item comes from `GET /Items/{id}` over the egress client. The plan
//! plays the server's transcoded master playlist: `Relay` mode, so the
//! browser only ever sees the minted `/api/media/proxy/{token}` URL.
//! Every request URL carries the key, so every error from `reqwest` is
//! stripped of its URL before it can reach a message.

use std::collections::HashMap;
use std::fmt::Write as _;

use reqwest::StatusCode;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use sha2::{Digest, Sha256};
use url::Url;

use super::JellyfinLink;
use super::item_chapters::{ChapterDto, item_chapters};
use super::renditions::{self, Rendition, SOURCE};
use super::tracks::{
    MediaAttachmentDto, MediaStreamDto, SourceTracks, default_audio_index, video_height,
};
use crate::config::JellyfinServer;
use crate::model::{ResolveFailure, ResolvedMedia};
use crate::upstream::upstream_buffered_client;
use bakawatch_schema::room::MediaStream;
use bakawatch_schema::room::SourceKind;
use bakawatch_schema::shared::PlaybackMode;

/// Bitrate ceiling sent with the video master playlist request. Jellyfin caps
/// the transcode to its own quality target for the source, so this only says
/// "the best quality the source allows": without a video bitrate the endpoint
/// falls back to a ~240p transcoding profile.
pub const MAX_STREAMING_BITRATE: u64 = 120_000_000;

/// Jellyfin reports `RunTimeTicks` in 100 ns units.
pub(super) const TICKS_PER_SECOND: i64 = 10_000_000;

/// Failure text for an item Jellyfin does not know (404 or an empty list).
const ITEM_NOT_FOUND: &str = "Jellyfin item not found (it may have been removed)";

/// `Fields` for the item query: sources and their streams for tracks, and chapters.
const ITEM_FIELDS: &str = "MediaSources,MediaStreams,Chapters";

/// `GET /Items?ids=...` answer: the matching items.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct ItemsPage {
    #[serde(default)]
    items: Vec<ItemDto>,
}

/// The subset of one item from `GET /Items?ids=...` the resolver reads.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(super) struct ItemDto {
    #[serde(rename = "Type")]
    pub(super) kind: String,
    name: String,
    /// Owning series of a season or episode (`SeriesId`).
    #[serde(default)]
    pub(super) series_id: Option<String>,
    #[serde(default)]
    series_name: Option<String>,
    #[serde(default)]
    parent_index_number: Option<i64>,
    #[serde(default)]
    index_number: Option<i64>,
    #[serde(default)]
    run_time_ticks: Option<i64>,
    #[serde(default)]
    media_sources: Vec<MediaSourceDto>,
    #[serde(default)]
    pub(super) chapters: Vec<ChapterDto>,
    #[serde(default)]
    image_tags: HashMap<String, String>,
}

/// One entry of `MediaSources`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct MediaSourceDto {
    id: String,
    #[serde(default)]
    media_streams: Vec<MediaStreamDto>,
    #[serde(default)]
    media_attachments: Vec<MediaAttachmentDto>,
}

/// `GET <base>/<path>?<pairs...>&ApiKey=<key>`, decoded as JSON. Status and
/// transport failures map to fixed wording (see [`unreachable_text`]).
pub(super) async fn get_json<T: DeserializeOwned>(
    server: &JellyfinServer,
    path: &str,
    pairs: &[(&str, &str)],
) -> Result<T, ResolveFailure> {
    let client = upstream_buffered_client().map_err(|_| {
        ResolveFailure::MetadataFailed("resolver unavailable: egress client failed".to_owned())
    })?;
    let url = server.keyed_url(path, pairs)?;
    let response = client
        .get(url)
        .send()
        .await
        .map_err(|e| ResolveFailure::SourceUnreachable(unreachable_text(&e)))?;
    let status = response.status();
    if status == StatusCode::NOT_FOUND {
        return Err(ResolveFailure::MetadataFailed(ITEM_NOT_FOUND.to_owned()));
    }
    if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
        return Err(ResolveFailure::MetadataFailed(
            "Jellyfin rejected the configured API key".to_owned(),
        ));
    }
    if !status.is_success() {
        return Err(ResolveFailure::SourceUnreachable(format!(
            "Jellyfin answered HTTP {}",
            status.as_u16()
        )));
    }
    response
        .json::<T>()
        .await
        .map_err(|_| ResolveFailure::MetadataFailed("unexpected response from Jellyfin".to_owned()))
}

/// Deterministic Jellyfin `PlaySessionId` for one transcode choice: the first
/// 16 bytes of a SHA-256 over `parts`, as 32 lowercase hex characters (the
/// shape Jellyfin uses for session ids). The same parts always give the same
/// id, so a manifest re-fetch reuses the job; a different part gives a new one.
/// Parts are ids and numbers, never NUL, so the NUL separator is unambiguous.
fn play_session_id(parts: &[&str]) -> String {
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update(part.as_bytes());
        hasher.update([0u8]);
    }
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(32);
    for byte in &digest[..16] {
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

/// Fixed wording for a transport failure. The `reqwest` text can carry the
/// request URL, which holds the key, so it is never used.
fn unreachable_text(error: &reqwest::Error) -> String {
    if error.is_timeout() {
        "the Jellyfin server did not answer in time".to_owned()
    } else {
        "the Jellyfin server could not be reached".to_owned()
    }
}

impl JellyfinServer {
    /// `<base>/<path>?<pairs...>&ApiKey=<key>`. The key is always last.
    pub(super) fn keyed_url(
        &self,
        path: &str,
        pairs: &[(&str, &str)],
    ) -> Result<Url, ResolveFailure> {
        let mut url = Url::parse(&format!("{}/{path}", self.base_url))
            .map_err(|_| ResolveFailure::MetadataFailed("invalid Jellyfin base URL".to_owned()))?;
        {
            let mut query = url.query_pairs_mut();
            for (key, value) in pairs {
                query.append_pair(key, value);
            }
            query.append_pair("ApiKey", self.api_key.expose());
        }
        Ok(url)
    }

    /// `Videos/{id}/master.m3u8` for one item and media source. `audio_index`
    /// picks the audio stream (`AudioStreamIndex`); `None` keeps Jellyfin's
    /// default audio.
    ///
    /// Each choice carries its own `PlaySessionId`. Jellyfin keys its transcode
    /// job on the session, not on the request parameters, so the session covers
    /// the audio pick and the transcode profile: a different pick, or a changed
    /// bitrate ceiling, must not reuse the running job.
    pub(super) fn video_master_url(
        &self,
        item_id: &str,
        media_source_id: &str,
        audio_index: Option<i64>,
        rendition: Rendition,
    ) -> Result<Url, ResolveFailure> {
        let bitrate = rendition.bitrate.to_string();
        let index = audio_index.map(|index| index.to_string());
        let height = rendition.max_height.map(|height| height.to_string());
        let mut parts = vec![
            "video",
            item_id,
            media_source_id,
            index.as_deref().unwrap_or("default"),
            bitrate.as_str(),
        ];
        if let Some(height) = height.as_deref() {
            parts.push(height);
        }
        let session = play_session_id(&parts);
        let mut pairs = vec![
            ("MediaSourceId", media_source_id),
            ("PlaySessionId", session.as_str()),
            ("VideoCodec", "h264"),
            ("AudioCodec", "aac"),
            ("SegmentContainer", "ts"),
            // Jellyfin 12.4 honours `VideoBitRate` here and ignores
            // `MaxStreamingBitrate`, whose absence caps the transcode at 240p.
            ("VideoBitRate", bitrate.as_str()),
        ];
        if let Some(index) = index.as_deref() {
            pairs.push(("AudioStreamIndex", index));
        }
        if let Some(height) = height.as_deref() {
            pairs.push(("MaxHeight", height));
        }
        self.keyed_url(&format!("Videos/{item_id}/master.m3u8"), &pairs)
    }

    /// `GET /Items?ids={id}` with the server key. Jellyfin 12.4 answers
    /// `GET /Items/{id}` with 400 unless a user id is given, and an API key has no
    /// user; the list query needs none. List items carry `MediaSources` (with
    /// their streams) only when asked for in `Fields`.
    pub(super) async fn fetch_item(&self, item_id: &str) -> Result<ItemDto, ResolveFailure> {
        let page: ItemsPage =
            get_json(self, "Items", &[("ids", item_id), ("Fields", ITEM_FIELDS)]).await?;
        page.items
            .into_iter()
            .next()
            .ok_or_else(|| ResolveFailure::MetadataFailed(ITEM_NOT_FOUND.to_owned()))
    }

    /// The item's default playable master: `Videos/{id}/master.m3u8` (or
    /// `Audio/{id}/master.m3u8` for audio items), with the transcode params.
    fn audio_master_url(
        &self,
        item_id: &str,
        media_source_id: &str,
    ) -> Result<Url, ResolveFailure> {
        let bitrate = MAX_STREAMING_BITRATE.to_string();
        let session = play_session_id(&["audio", item_id, media_source_id]);
        let pairs = [
            ("MediaSourceId", media_source_id),
            ("PlaySessionId", session.as_str()),
            ("AudioCodec", "aac"),
            ("SegmentContainer", "ts"),
            ("MaxStreamingBitrate", bitrate.as_str()),
        ];
        self.keyed_url(&format!("Audio/{item_id}/master.m3u8"), &pairs)
    }
}

impl ItemDto {
    /// Title from the item: `Series SxxEyy – Name` for an episode with its
    /// series and numbers, else the item name.
    fn display_title(&self) -> String {
        match (
            self.kind.as_str(),
            self.series_name.as_deref().map(str::trim),
            self.parent_index_number,
            self.index_number,
        ) {
            ("Episode", Some(series), Some(season), Some(episode)) if !series.is_empty() => {
                format!("{series} S{season:02}E{episode:02} – {}", self.name)
            }
            _ => self.name.clone(),
        }
    }
}

impl JellyfinLink<'_> {
    /// Resolve one classified link to its relay plan.
    ///
    /// `source_url` is the key-free item page link. The master URL and the
    /// thumbnail URL keep the key: the caller mints them before anything is
    /// stored or returned.
    ///
    /// # Errors
    ///
    /// Item not found (404), key rejected (401/403), unsupported item type,
    /// unreachable server, or an unexpected body. No message carries the key.
    pub async fn resolve_link(&self) -> Result<ResolvedMedia, ResolveFailure> {
        let item = self.server.fetch_item(&self.item_id).await?;
        let audio = match item.kind.as_str() {
            "Movie" | "Episode" | "Video" => false,
            "Audio" => true,
            "Series" | "Season" => {
                return Err(ResolveFailure::MetadataFailed(
                    "Jellyfin series and season links import as a playlist, not a single item"
                        .to_owned(),
                ));
            }
            other => {
                return Err(ResolveFailure::MetadataFailed(format!(
                    "unsupported Jellyfin item type: {other}"
                )));
            }
        };
        let source = item.media_sources.first();
        let media_source_id =
            source.map_or_else(|| self.item_id.clone(), |source| source.id.clone());
        let streams = source.map_or(&[][..], |source| source.media_streams.as_slice());
        let attachments = source.map_or(&[][..], |source| source.media_attachments.as_slice());
        let (master, tracks, media_streams) = if audio {
            let master = self
                .server
                .audio_master_url(&self.item_id, &media_source_id)?;
            let only = MediaStream {
                id: "default".to_owned(),
                src: master.to_string(),
                height: None,
                label: "Transcoded".to_owned(),
                codecs: None,
                adaptive: true,
            };
            (master, SourceTracks::default(), vec![only])
        } else {
            // The item plays the audio track the player lists first, so the audio
            // heard is the one the viewer sees checked (not Jellyfin's own pick).
            let index = default_audio_index(streams);
            let master =
                self.server
                    .video_master_url(&self.item_id, &media_source_id, index, SOURCE)?;
            let video = renditions::video_streams(
                self.server,
                &self.item_id,
                &media_source_id,
                index,
                video_height(streams),
            )?;
            let mut tracks = self
                .server
                .source_tracks(&self.item_id, &media_source_id, streams)?;
            super::fonts::attach_styled_fonts(
                self.server,
                &self.item_id,
                &media_source_id,
                attachments,
                &mut tracks.text,
            )
            .await;
            (master, tracks, video)
        };
        let duration_secs = item
            .run_time_ticks
            .filter(|ticks| *ticks > 0)
            .and_then(|ticks| u64::try_from(ticks / TICKS_PER_SECOND).ok());
        let thumbnail_url = if item.image_tags.contains_key("Primary") {
            Some(
                self.server
                    .keyed_url(&format!("Items/{}/Images/Primary", self.item_id), &[])?,
            )
        } else {
            None
        };
        Ok(ResolvedMedia {
            source_url: self.server.item_page_url(&self.item_id),
            playable_url: master.to_string(),
            title: item.display_title(),
            author: None,
            duration_secs,
            playback_mode: PlaybackMode::Relay,
            source_kind: SourceKind::Direct,
            streams: media_streams,
            default_stream_id: Some("default".to_owned()),
            text_tracks: tracks.text,
            audio_tracks: tracks.audio,
            is_live: false,
            paired_hls: None,
            thumbnail_url: thumbnail_url.map(|url| url.to_string()),
            unavailable_text_tracks: tracks.unavailable,
            chapters: item_chapters(&item.chapters, duration_secs),
            sponsor_segments: Vec::new(),
        })
    }
}
