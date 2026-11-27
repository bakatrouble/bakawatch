//! Playlist items: the merged view of one queue entry.
//!
//! A [`PlaylistItem`] carries the durable fields (name, source, duration,
//! thumbnail, author, chapters, sponsor segments, local-file stamps) and the
//! resolver fields (ingest status and error, playback plan, streams, tracks,
//! liveness). Storage keeps the two apart: the durable fields are SQL rows and
//! the resolver fields are one Valkey key per item. [`split`](super::split)
//! projects a merged item into both halves and merges them back.

use serde::{Deserialize, Serialize};

#[cfg(feature = "sea-orm")]
use sea_orm::{DeriveActiveEnum, EnumIter};

use super::media::{AudioTrack, MediaStream, TextTrack};
use super::sponsor::SponsorSegment;

/// Where a playlist item's media comes from: a remote URL the resolver
/// fetches, or a local file its provider serves. The stored text
/// (`playlist_items.source_kind`) and the wire text are the camelCase names.
/// @openapi
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "sea-orm", derive(EnumIter, DeriveActiveEnum))]
#[cfg_attr(
    feature = "sea-orm",
    sea_orm(
        rs_type = "String",
        rename_all = "camelCase",
        db_type = "String(sea_orm::sea_query::StringLen::None)"
    )
)]
#[serde(rename_all = "camelCase")]
pub enum ItemSourceKind {
    /// A URL the resolver fetches (YouTube, direct links, Jellyfin).
    #[default]
    RemoteUrl,
    /// A file the media provider serves under `localMediaId`.
    LocalFile,
}

/// What kind of source produced a resolution. Not stored: a value of the
/// resolver's result, carried to the caller that picks the playback path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SourceKind {
    /// YouTube/Vimeo iframe path: no yt-dlp ran.
    Native,
    /// Direct file or shaped HLS URL resolved without yt-dlp metadata.
    Direct,
    /// yt-dlp extract produced the ladder.
    Extracted,
}

/// One chapter of a playlist item: a labelled span of the timeline.
/// Sorted by start, inside the item's duration, never overlapping the next.
/// @openapi
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistChapter {
    /// Chapter start on the item timeline (ms).
    pub start_ms: u64,
    /// Chapter end on the item timeline (ms), after the start.
    pub end_ms: u64,
    /// Chapter title from the extractor; empty when the extractor gave none.
    #[serde(default)]
    pub title: String,
}

/// One playlist entry, merged from its durable and resolver halves.
/// Absent optional fields are omitted from the wire, as before the split.
/// @openapi
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistItem {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub source_kind: ItemSourceKind,
    #[serde(default)]
    pub source_url: String,
    /// Resolver: `direct`, `relay`, or empty until resolved.
    #[serde(default)]
    pub playback_mode: String,
    /// Resolver: the default playable URL (minted when relayed).
    #[serde(default)]
    pub playable_url: String,
    /// Resolver: `resolving`, `ready`, or `error`.
    #[serde(default)]
    pub ingest_status: String,
    /// Resolver or player error message, when the item failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ingest_error: Option<String>,
    /// Known length in seconds (durable).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_seconds: Option<f64>,
    /// Known length in milliseconds (durable; read as an alias of `durationSeconds`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<f64>,
    /// Thumbnail URL (durable): a minted upstream image or a generated thumbnail.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumbnail_url: Option<String>,
    /// Channel or uploader name (durable).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    /// Playlist id this item was imported from (durable).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub imported_from_playlist_id: Option<String>,
    /// Provider's local media id for `localFile` items (durable).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_media_id: Option<String>,
    /// Provider-declared MIME type of a local file (durable).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_mime_type: Option<String>,
    /// Provider-declared size of a local file in bytes (durable).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_size_bytes: Option<u64>,
    /// User id of the member who added a local file (durable).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_origin_user_id: Option<String>,
    /// Resolver: whether the item is a live broadcast.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_live: Option<bool>,
    /// Resolver: selectable streams. Omitted when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub media_streams: Vec<MediaStream>,
    /// Resolver: caption tracks. Omitted when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub text_tracks: Vec<TextTrack>,
    /// Resolver: audio renditions. Omitted when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub audio_tracks: Vec<AudioTrack>,
    /// Resolver: subtitle labels the resolver cannot serve as text.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unavailable_text_tracks: Vec<String>,
    /// Resolver: id of the default stream, when any stream exists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_stream_id: Option<String>,
    /// Chapters from the resolver (two or more, or none). Omitted when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub chapters: Vec<PlaylistChapter>,
    /// SponsorBlock segments fetched at resolve (YouTube items only). Omitted when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sponsor_segments: Vec<SponsorSegment>,
}

impl PlaylistItem {
    /// Whether the item is a lazy remote item: still `resolving` with a
    /// source URL to resolve. Its first play must run the resolver; a local
    /// file waits for its provider instead (empty source URL), and a ready
    /// or failed item has nothing left to run.
    #[must_use]
    pub fn is_lazy_remote(&self) -> bool {
        self.ingest_status == "resolving" && !self.source_url.trim().is_empty()
    }

    /// Whether the resolver stamped this item as a live broadcast.
    #[must_use]
    pub fn is_live_broadcast(&self) -> bool {
        self.is_live == Some(true)
    }

    /// Known item length in ms, if any: `durationSeconds` (preferred) or `durationMs`.
    /// Non-positive/non-finite reads as unknown — the same source the playback seek
    /// clamp, the `ended` rule, and the duration probe agree on.
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        reason = "guarded: finite positive ms within i64 range; `as` saturates"
    )]
    #[must_use]
    pub fn known_duration_ms(&self) -> Option<i64> {
        let ms = match (self.duration_seconds, self.duration_ms) {
            (Some(s), _) if s.is_finite() && s > 0.0 => s * 1000.0,
            (_, Some(m)) if m.is_finite() && m > 0.0 => m,
            _ => return None,
        };
        if ms.is_finite() && ms > 0.0 && ms <= i64::MAX as f64 {
            Some(ms.floor() as i64)
        } else {
            None
        }
    }

    /// Known item length in seconds, if any: `durationSeconds` or `durationMs`
    /// extras, reusing the playback duration source so the probe, the seek clamp,
    /// and the `ended` check agree on what "known" means.
    #[must_use]
    #[allow(
        clippy::cast_precision_loss,
        reason = "item durations are ms-scale; exact in f64."
    )]
    pub fn known_duration_secs(&self) -> Option<f64> {
        self.known_duration_ms().map(|ms| ms as f64 / 1000.0)
    }

    /// Served thumbnail for the item, if one was stamped.
    #[must_use]
    pub fn served_thumbnail_url(&self) -> Option<&str> {
        self.thumbnail_url.as_deref()
    }
}
