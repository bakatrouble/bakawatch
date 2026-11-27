//! The two storage projections of a playlist item.
//!
//! [`DurableItem`] is the item's SQL row plus its chapter and segment rows.
//! [`ResolvedItem`] is the resolver's output, stored as JSON under one Valkey
//! key per item. A missing resolved key reads as the pending state: a remote
//! item is `resolving` (its first play runs the resolver), and a local file
//! waits for its provider's `local-media:ready`.

use serde::{Deserialize, Serialize};

use super::media::{AudioTrack, MediaStream, TextTrack};
use super::playlist::{ItemSourceKind, PlaylistChapter, PlaylistItem};
use super::sponsor::SponsorSegment;

/// The durable half of one playlist item (SQL).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DurableItem {
    pub id: String,
    pub name: String,
    pub source_kind: ItemSourceKind,
    pub source_url: String,
    pub duration_seconds: Option<f64>,
    pub duration_ms: Option<f64>,
    pub thumbnail_url: Option<String>,
    pub author: Option<String>,
    pub imported_from_playlist_id: Option<String>,
    pub local_media_id: Option<String>,
    pub local_mime_type: Option<String>,
    pub local_size_bytes: Option<u64>,
    pub local_origin_user_id: Option<String>,
    pub chapters: Vec<PlaylistChapter>,
    pub sponsor_segments: Vec<SponsorSegment>,
}

/// The resolver's output for one playlist item (one Valkey key per item).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedItem {
    pub ingest_status: String,
    #[serde(default)]
    pub ingest_error: Option<String>,
    #[serde(default)]
    pub playback_mode: String,
    #[serde(default)]
    pub playable_url: String,
    #[serde(default)]
    pub media_streams: Vec<MediaStream>,
    #[serde(default)]
    pub text_tracks: Vec<TextTrack>,
    #[serde(default)]
    pub audio_tracks: Vec<AudioTrack>,
    #[serde(default)]
    pub unavailable_text_tracks: Vec<String>,
    #[serde(default)]
    pub default_stream_id: Option<String>,
    #[serde(default)]
    pub is_live: Option<bool>,
}

impl ResolvedItem {
    /// The state of an item with no resolved key yet. A local file is
    /// `relay` from the start; every other item has no plan until resolved.
    #[must_use]
    pub fn pending(source_kind: ItemSourceKind) -> Self {
        Self {
            ingest_status: "resolving".to_owned(),
            ingest_error: None,
            playback_mode: if source_kind == ItemSourceKind::LocalFile {
                "relay".to_owned()
            } else {
                String::new()
            },
            playable_url: String::new(),
            media_streams: Vec::new(),
            text_tracks: Vec::new(),
            audio_tracks: Vec::new(),
            unavailable_text_tracks: Vec::new(),
            default_stream_id: None,
            is_live: None,
        }
    }
}

impl From<&PlaylistItem> for ResolvedItem {
    /// Project the resolver fields out of a merged item.
    fn from(item: &PlaylistItem) -> Self {
        Self {
            ingest_status: item.ingest_status.clone(),
            ingest_error: item.ingest_error.clone(),
            playback_mode: item.playback_mode.clone(),
            playable_url: item.playable_url.clone(),
            media_streams: item.media_streams.clone(),
            text_tracks: item.text_tracks.clone(),
            audio_tracks: item.audio_tracks.clone(),
            unavailable_text_tracks: item.unavailable_text_tracks.clone(),
            default_stream_id: item.default_stream_id.clone(),
            is_live: item.is_live,
        }
    }
}

impl DurableItem {
    /// Merge this durable item with its resolved half into the working item.
    #[must_use]
    pub fn merge(self, resolved: &ResolvedItem) -> PlaylistItem {
        PlaylistItem {
            id: self.id,
            name: self.name,
            source_kind: self.source_kind,
            source_url: self.source_url,
            playback_mode: resolved.playback_mode.clone(),
            playable_url: resolved.playable_url.clone(),
            ingest_status: resolved.ingest_status.clone(),
            ingest_error: resolved.ingest_error.clone(),
            duration_seconds: self.duration_seconds,
            duration_ms: self.duration_ms,
            thumbnail_url: self.thumbnail_url,
            author: self.author,
            imported_from_playlist_id: self.imported_from_playlist_id,
            local_media_id: self.local_media_id,
            local_mime_type: self.local_mime_type,
            local_size_bytes: self.local_size_bytes,
            local_origin_user_id: self.local_origin_user_id,
            is_live: resolved.is_live,
            media_streams: resolved.media_streams.clone(),
            text_tracks: resolved.text_tracks.clone(),
            audio_tracks: resolved.audio_tracks.clone(),
            unavailable_text_tracks: resolved.unavailable_text_tracks.clone(),
            default_stream_id: resolved.default_stream_id.clone(),
            chapters: self.chapters,
            sponsor_segments: self.sponsor_segments,
        }
    }
}

impl From<&PlaylistItem> for DurableItem {
    /// Project the durable fields out of a merged item.
    fn from(item: &PlaylistItem) -> Self {
        Self {
            id: item.id.clone(),
            name: item.name.clone(),
            source_kind: item.source_kind,
            source_url: item.source_url.clone(),
            duration_seconds: item.duration_seconds,
            duration_ms: item.duration_ms,
            thumbnail_url: item.thumbnail_url.clone(),
            author: item.author.clone(),
            imported_from_playlist_id: item.imported_from_playlist_id.clone(),
            local_media_id: item.local_media_id.clone(),
            local_mime_type: item.local_mime_type.clone(),
            local_size_bytes: item.local_size_bytes,
            local_origin_user_id: item.local_origin_user_id.clone(),
            chapters: item.chapters.clone(),
            sponsor_segments: item.sponsor_segments.clone(),
        }
    }
}
