//! Playable-media value types the resolved playlist items carry: streams,
//! caption tracks, and audio renditions. Pure serde types; the resolver
//! pipeline that builds them lives in `bakawatch-media`.

use serde::{Deserialize, Serialize};

/// One selectable stream. `serde` is camelCase for later wire use.
/// @openapi
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaStream {
    /// Stream id (`auto` for adaptive, yt-dlp `format_id` otherwise).
    pub id: String,
    /// Source URL (unminted when relay is planned; the mint step replaces it).
    pub src: String,
    /// Frame height in px; `None` for adaptive manifests.
    pub height: Option<u32>,
    /// Display label (`Auto`, `720p`, ...).
    pub label: String,
    /// Combined `vcodec,acodec` string, when known.
    pub codecs: Option<String>,
    /// True for HLS/DASH manifests (ABR lives in the player menu).
    pub adaptive: bool,
}

/// Track kind: manual upload vs machine-generated caption.
/// @openapi
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TrackKind {
    /// Automatically generated caption.
    Captions,
    /// Human-uploaded subtitle.
    Subtitles,
}

/// One playlist text track. `serde` is camelCase for later wire use.
/// @openapi
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TextTrack {
    /// Track id (`{language}-{position}`, 1-based).
    pub id: String,
    /// Source URL: raw upstream URL until the mint step proxies it.
    pub src: String,
    /// Display label (track name or language, ≤64 chars).
    pub label: String,
    /// BCP-47 language tag, when known.
    pub language: Option<String>,
    /// Manual subtitle vs automatic caption.
    pub kind: TrackKind,
    /// Container format (`vtt`, `srt`, ...). Wire name `type`.
    #[serde(rename = "type")]
    pub track_type: String,
    /// True for the original-language track (else the first track).
    pub is_default: bool,
    /// Fonts a styled (ASS/SSA) track is drawn with, as minted proxy URLs,
    /// the source's own fonts first. Empty for WebVTT and when none exist.
    #[serde(default)]
    pub fonts: Vec<String>,
    /// True while `src` is unminted. Skipped on the wire (server-internal
    /// mint flag, never sent to clients).
    #[serde(skip_serializing)]
    #[serde(default)]
    pub needs_mint: bool,
}

/// One playlist audio track. `serde` is camelCase for later wire use.
/// @openapi
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioTrack {
    /// yt-dlp `format_id` of the chosen rendition for this language.
    pub id: String,
    /// Display label (note prefix or language, ≤64 chars).
    pub label: String,
    /// BCP-47 language tag, when reported.
    pub language: Option<String>,
    /// True for the default (original-language, else first) track.
    pub is_default: bool,
    /// True when the note marks an auto-dubbed rendition.
    pub auto_dubbed: bool,
    /// Playable source of this track on its own (Jellyfin: the transcoded
    /// master with `AudioStreamIndex`). Unminted until the mint step
    /// replaces it; absent for yt-dlp renditions, which play through the
    /// paired master.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub src: Option<String>,
    /// Quality ladder of this track (Jellyfin): one stream per quality, each
    /// a master that carries this track's audio, so a pinned quality plays
    /// the chosen track. Empty when the track has no ladder of its own
    /// (yt-dlp renditions, or a source without a known height).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub streams: Vec<MediaStream>,
}
