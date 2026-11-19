//! Playlist preview over WS (`PLAN.md` §2.9 steps 1–4, T23).
//!
//! `playlist:preview {url}` (owner or moderator only; the gate and the
//! 30/min-per-user bucket run in the router before this module): the URL is
//! validated with the SSRF rules, the entries are enumerated in flat mode
//! through [`YtDlp::fetch_playlist`], which calls the crate's
//! `Downloader::fetch_playlist_infos` — the crate runs yt-dlp with
//! `--flat-playlist` itself, so no new CLI call was needed — the list is
//! capped at `PLAYLIST_IMPORT_MAX_ITEMS` (`truncated` when cut), each entry
//! is flagged `duplicate` (same canonical video URL already in the room
//! playlist or repeated inside the preview) and `unavailable` (with the
//! reason yt-dlp reported), and the preview is stored as JSON under
//! `playlist:preview:{previewId}` (TTL 900 s) bound to the room id and the
//! caller. The reply is `playlist:preview:result`.
//!
//! Flat entries carry no live flag in the crate model, so `isLive` is always
//! false here; live items are marked during lazy resolution at import (T24).

use std::collections::HashSet;

use async_trait::async_trait;
use base64::Engine as _;
use rand::RngExt as _;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use url::Url;

use super::dispatch::router::{INVALID_PAYLOAD_CODE, error_event};
use super::playlist_cmd::{RESOLVE_FAILED_CODE, SSRF_BLOCKED_CODE};
use crate::media::url_safety::AllowList;
use crate::media::url_safety::UrlSafetyError;
use crate::media::url_safety::assert_public_http_url_resolved_with_allowlist;
use crate::media::url_safety::dns::DnsLookup;
use crate::media::ytdlp::{YtDlp, YtDlpError};
use crate::storage::valkey::Store;
use crate::storage::valkey::keys;

/// C2S message type handled here (§2.3).
pub const PREVIEW_MESSAGE_TYPE: &str = "playlist:preview";
/// S2C result type (§2.3).
pub const PREVIEW_RESULT_TYPE: &str = "playlist:preview:result";
/// `room:error` code when flat enumeration exceeds its wall-clock budget.
pub const PREVIEW_TIMEOUT_CODE: &str = "preview_timeout";

/// One flat playlist entry, as enumerated (fake in tests, mapped from the
/// crate [`yt_dlp::model::playlist::PlaylistEntry`] in production).
#[derive(Debug, Clone, PartialEq)]
pub struct RawEntry {
    /// Direct video URL reported by yt-dlp.
    pub url: String,
    /// Entry title (falls back to the video id when yt-dlp reports none).
    pub title: String,
    /// Duration in seconds, when the extractor reported one.
    pub duration_secs: Option<f64>,
    /// Reason the entry cannot be imported, when yt-dlp flagged it
    /// (private, deleted, age-gated, …). `None` means available.
    pub unavailable: Option<String>,
}

impl From<&yt_dlp::model::playlist::PlaylistEntry> for RawEntry {
    fn from(entry: &yt_dlp::model::playlist::PlaylistEntry) -> Self {
        let unavailable = if entry.is_available() {
            None
        } else {
            Some(
                entry
                    .availability
                    .clone()
                    .unwrap_or_else(|| "unavailable".to_owned()),
            )
        };
        let title = if entry.title.trim().is_empty() {
            entry.id.clone()
        } else {
            entry.title.clone()
        };
        Self {
            url: entry.url.clone(),
            title,
            duration_secs: entry.duration,
            unavailable,
        }
    }
}

/// One stored preview entry; [`PreviewEntry::view`] renders the S2C shape
/// (`{entryId, index, title, durationSeconds?, isLive, duplicate,
/// unavailable?}` — the stored `url` never goes on the wire here).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PreviewEntry {
    /// Stable within the preview: `entry-{index}`.
    pub entry_id: String,
    /// 0-based position in the (possibly truncated) preview.
    pub index: usize,
    /// Video URL, kept server-side for the T24 import re-check.
    pub url: String,
    /// Entry title.
    pub title: String,
    /// Duration in seconds, when known.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub duration_secs: Option<f64>,
    /// Always false: flat entries carry no live flag (§2.9 step 6 marks
    /// live items during lazy resolution).
    #[serde(default)]
    pub is_live: bool,
    /// Same canonical URL already in the room playlist or repeated inside
    /// this preview.
    #[serde(default)]
    pub duplicate: bool,
    /// Unavailability reason; absent when the entry can be imported.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub unavailable: Option<String>,
}

impl PreviewEntry {
    /// S2C view of one entry (no stored URL).
    #[must_use]
    pub fn view(&self) -> Value {
        let mut view = json!({
            "entryId": self.entry_id,
            "index": self.index,
            "title": self.title,
            "isLive": self.is_live,
            "duplicate": self.duplicate,
        });
        if let Some(duration) = self.duration_secs {
            view["durationSeconds"] = json!(duration);
        }
        if let Some(reason) = &self.unavailable {
            view["unavailable"] = json!(reason);
        }
        view
    }
}

/// Stored preview record: bound to the room and the caller (T24 checks both
/// before importing).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PreviewRecord {
    /// Random 16-byte url-safe id.
    pub preview_id: String,
    /// Room the preview was taken for.
    pub room_id: String,
    /// Caller (account uid or anonymous user id) that requested it.
    pub caller_id: String,
    /// Entries after truncation.
    pub entries: Vec<PreviewEntry>,
    /// True when enumeration was cut at `PLAYLIST_IMPORT_MAX_ITEMS`.
    pub truncated: bool,
}

/// Preview failure, mapped to a `room:error` code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreviewError {
    /// Missing or unparsable URL.
    InvalidPayload,
    /// SSRF rejection; carries the safety reason for the client.
    Ssrf(String),
    /// Flat enumeration exceeded `YTDLP_TIMEOUT_MS`.
    Timeout,
    /// Enumeration failed for another reason (private playlist, …).
    FetchFailed(String),
}

impl PreviewError {
    /// Wire code for the `room:error` nack.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidPayload => INVALID_PAYLOAD_CODE,
            Self::Ssrf(_) => SSRF_BLOCKED_CODE,
            Self::Timeout => PREVIEW_TIMEOUT_CODE,
            Self::FetchFailed(_) => RESOLVE_FAILED_CODE,
        }
    }

    /// `room:error` event; SSRF/timeout/fetch failures carry the reason.
    #[must_use]
    pub fn event(&self) -> Value {
        match self {
            Self::InvalidPayload => error_event(self.code(), None),
            Self::Ssrf(reason) | Self::FetchFailed(reason) => {
                json!({"type": "room:error",
                       "payload": {"code": self.code(), "reason": reason}})
            }
            Self::Timeout => {
                json!({"type": "room:error",
                       "payload": {"code": self.code(),
                                  "reason": "playlist enumeration timed out"}})
            }
        }
    }
}

/// Canonical form for duplicate comparison: trimmed. Video ids are
/// case-sensitive, so no case folding.
#[must_use]
pub fn canonical_video_url(url: &str) -> String {
    url.trim().to_owned()
}

/// Build the preview entries: cap at `cap`, flag duplicates against the
/// room playlist URLs and within the preview (first occurrence wins).
#[must_use]
pub fn build_preview_entries(
    raw: &[RawEntry],
    existing_urls: &[String],
    cap: usize,
) -> (Vec<PreviewEntry>, bool) {
    let truncated = raw.len() > cap;
    let mut seen: HashSet<String> = existing_urls
        .iter()
        .map(|url| canonical_video_url(url))
        .filter(|url| !url.is_empty())
        .collect();
    let entries = raw
        .iter()
        .take(cap)
        .enumerate()
        .map(|(index, entry)| {
            let canonical = canonical_video_url(&entry.url);
            let duplicate = !canonical.is_empty() && !seen.insert(canonical);
            PreviewEntry {
                entry_id: format!("entry-{index}"),
                index,
                url: entry.url.clone(),
                title: entry.title.clone(),
                duration_secs: entry.duration_secs,
                is_live: false,
                duplicate,
                unavailable: entry.unavailable.clone(),
            }
        })
        .collect();
    (entries, truncated)
}

/// Random 16-byte url-safe preview id (no padding, 22 chars).
#[must_use]
pub fn new_preview_id() -> String {
    let mut bytes = [0u8; 16];
    rand::rng().fill(&mut bytes[..]);
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

/// Validate the preview URL: empty input is `invalid_payload`, SSRF
/// rejections (including DNS re-resolution) carry their reason.
pub fn validate_preview_url(
    url_raw: &str,
    dns: &dyn DnsLookup,
    allow: &AllowList,
) -> Result<Url, PreviewError> {
    let url = url_raw.trim();
    if url.is_empty() {
        return Err(PreviewError::InvalidPayload);
    }
    assert_public_http_url_resolved_with_allowlist(url, dns, allow).map_err(|err| match err {
        UrlSafetyError::InvalidUrl | UrlSafetyError::UnsupportedScheme => {
            PreviewError::InvalidPayload
        }
        other => PreviewError::Ssrf(other.to_string()),
    })
}

/// Flat enumeration through the T16 wrapper (crate playlist API).
pub async fn fetch_flat_entries(ytdlp: &YtDlp, url: &str) -> Result<Vec<RawEntry>, YtDlpError> {
    let playlist = ytdlp.fetch_playlist(url).await?;
    Ok(playlist.entries.iter().map(RawEntry::from).collect())
}

/// Map an enumeration failure to its `room:error` (timeout gets the
/// timeout code, everything else `resolve_failed` with the reason).
#[must_use]
pub fn fetch_error_event(err: &YtDlpError) -> Value {
    match err {
        YtDlpError::Timeout { .. } => PreviewError::Timeout.event(),
        other => PreviewError::FetchFailed(other.to_string()).event(),
    }
}

/// `playlist:preview:result` event for a stored record.
#[must_use]
pub fn preview_result_event(record: &PreviewRecord) -> Value {
    json!({
        "type": PREVIEW_RESULT_TYPE,
        "previewId": record.preview_id,
        "truncated": record.truncated,
        "entries": record.entries.iter().map(PreviewEntry::view).collect::<Vec<_>>(),
    })
}

/// Key-value surface a preview needs: indexed put plus read. Implemented
/// for [`Store`]; tests use the in-process test backend.
#[async_trait]
pub trait PreviewStore {
    /// Store `value` under `key` for `ttl_secs` seconds and add `preview_id`
    /// to the room's preview index (`playlist:room:{room}:previews`), in one
    /// atomic step so room deletion never needs a keyspace SCAN.
    async fn put_preview(
        &self,
        key: String,
        value: String,
        ttl_secs: u64,
        room_id: &str,
        preview_id: &str,
    ) -> Result<(), String>;
    /// Read back a stored preview, if still present.
    async fn get_preview(&self, key: &str) -> Result<Option<String>, String>;
}

/// Preview write script, shared by [`Store`] and the in-process
/// `KevyStore` test backend: `SET` the preview with `EX`, then `SADD`
/// the room's preview index, in one atomic step so room deletion never
/// needs a keyspace SCAN.
#[doc(hidden)]
pub const SAVE_PREVIEW_SCRIPT: &str = r#"redis.call("SET", KEYS[1], ARGV[1], "EX", ARGV[2])
redis.call("SADD", KEYS[2], ARGV[3])
return 1"#;

#[async_trait]
impl PreviewStore for Store {
    async fn put_preview(
        &self,
        key: String,
        value: String,
        ttl_secs: u64,
        room_id: &str,
        preview_id: &str,
    ) -> Result<(), String> {
        let index_key = keys::playlist_room_previews(room_id);
        self.eval::<i64>(
            SAVE_PREVIEW_SCRIPT,
            &[key.as_str(), index_key.as_str()],
            &[value.as_str(), &ttl_secs.to_string(), preview_id],
        )
        .await
        .map(|_| ())
        .map_err(|err| err.to_string())
    }

    async fn get_preview(&self, key: &str) -> Result<Option<String>, String> {
        self.get(key).await.map_err(|err| err.to_string())
    }
}

/// Persist a preview record under `playlist:preview:{previewId}` with the
/// §4 TTL of 900 s, indexed under `playlist:room:{room}:previews`.
pub async fn save_preview<S: PreviewStore + Sync>(
    store: &S,
    record: &PreviewRecord,
) -> Result<(), String> {
    let value = serde_json::to_string(record).map_err(|err| err.to_string())?;
    store
        .put_preview(
            keys::playlist_preview(&record.preview_id),
            value,
            crate::storage::valkey::PLAYLIST_PREVIEW_TTL_SECS,
            &record.room_id,
            &record.preview_id,
        )
        .await
}

/// Load a preview record by id (`None` when expired or unknown).
pub async fn load_preview<S: PreviewStore + Sync>(
    store: &S,
    preview_id: &str,
) -> Result<Option<PreviewRecord>, String> {
    let raw = store
        .get_preview(&keys::playlist_preview(preview_id))
        .await?;
    raw.map(|json| serde_json::from_str(&json).map_err(|err| err.to_string()))
        .transpose()
}

/// Whether `caller_id` may use `record` in `room_id`: bound to both, so a
/// different caller (or room) cannot import from it (checked again in T24).
#[must_use]
pub fn caller_may_use(record: &PreviewRecord, room_id: &str, caller_id: &str) -> bool {
    record.room_id == room_id && record.caller_id == caller_id
}
