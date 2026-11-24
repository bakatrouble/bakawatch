//! Media model types the playback model needs.
//!
//! Pure serde value types with no I/O. The pipeline builders
//! (`build_text_tracks`, `build_audio_tracks`, `pick_paired_hls`,
//! `resolve_media_source`, …) live beside them in this crate — they need
//! the extractor, the CORS prober, and the yt-dlp model types. Wire names
//! and serialization are unchanged.

use bakawatch_schema::room::{PlaylistChapter, SponsorSegment};
use bakawatch_schema::shared::PlaybackMode;
use serde::Serialize;
use std::fmt::Write as _;

/// What kind of source produced this resolution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SourceKind {
    /// YouTube/Vimeo iframe path: no yt-dlp ran.
    Native,
    /// Direct file or shaped HLS URL resolved without yt-dlp metadata.
    Direct,
    /// yt-dlp extract (T16) produced the ladder.
    Extracted,
}

/// One selectable stream. `serde` is camelCase for later wire use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaStream {
    /// Stream id (`auto` for adaptive, yt-dlp `format_id` otherwise).
    pub id: String,
    /// Source URL (unminted when relay is planned; T20 mints tokens).
    pub src: String,
    /// Frame height in px; `None` for adaptive manifests.
    pub height: Option<u32>,
    /// Display label (`Auto`, `720p`, …).
    pub label: String,
    /// Combined `vcodec,acodec` string, when known.
    pub codecs: Option<String>,
    /// True for HLS/DASH manifests (ABR lives in the player menu).
    pub adaptive: bool,
}

/// Track kind: manual upload vs machine-generated caption.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TrackKind {
    /// Automatically generated caption.
    Captions,
    /// Human-uploaded subtitle.
    Subtitles,
}

/// One playlist text track. `serde` is camelCase for later wire use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TextTrack {
    /// Track id (`{language}-{position}`, 1-based).
    pub id: String,
    /// Source URL: raw upstream URL until T20 mints the proxy token.
    pub src: String,
    /// Display label (track name or language, ≤64 chars).
    pub label: String,
    /// BCP-47 language tag, when known.
    pub language: Option<String>,
    /// Manual subtitle vs automatic caption.
    pub kind: TrackKind,
    /// Container format (`vtt`, `srt`, …). Wire name `type`.
    #[serde(rename = "type")]
    pub track_type: String,
    /// True for the original-language track (else the first track).
    pub is_default: bool,
    /// True while `src` is unminted. Skipped on the wire (server-internal
    /// mint flag, never sent to clients).
    #[serde(skip_serializing)]
    pub needs_mint: bool,
}

/// One playlist audio track. `serde` is camelCase for later wire use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub src: Option<String>,
}

/// One H.264 video-only HLS rung.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairedVideo {
    /// yt-dlp `format_id`.
    pub id: String,
    /// Source playlist URL (unminted; T20 proxies it).
    pub src: String,
    /// Frame height in px.
    pub height: u32,
    /// Frame width in px, when known.
    pub width: Option<u32>,
    /// Bitrate used to pick the best rung per height.
    pub bandwidth: u64,
    /// Video codec string (always `avc1.*` here).
    pub codec: String,
}

/// One shared AAC audio-only HLS rendition (one per language).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairedAudio {
    /// yt-dlp `format_id`.
    pub id: String,
    /// Source playlist URL (unminted; T20 proxies it).
    pub src: String,
    /// Audio codec string.
    pub codec: String,
    /// BCP-47 language tag, when reported (becomes `LANGUAGE`).
    pub language: Option<String>,
    /// Display name (becomes `NAME`).
    pub label: String,
}

/// A video ladder plus its audio renditions, with the generated master.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairedHls {
    /// One rung per height, tallest first.
    pub videos: Vec<PairedVideo>,
    /// Audio renditions, default (original-language, else first) first.
    pub audios: Vec<PairedAudio>,
    /// Generated master playlist (T20 serves/mints this).
    pub master_playlist: String,
}

/// Resolved media. `serde` is camelCase for later wire use.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedMedia {
    /// Original input URL.
    pub source_url: String,
    /// Default stream src (unminted when relay is planned).
    pub playable_url: String,
    /// Title (yt-dlp, else the seed name, else the URL).
    pub title: String,
    /// Channel/uploader name from the extractor (playlist item `author` extra).
    pub author: Option<String>,
    /// Duration in seconds, when known.
    pub duration_secs: Option<u64>,
    /// Playback plan for these URLs.
    pub playback_mode: PlaybackMode,
    /// Which pipeline branch resolved this.
    pub source_kind: SourceKind,
    /// Bounded selectable streams (≤ ladder rungs + one adaptive).
    pub streams: Vec<MediaStream>,
    /// Id of the default stream, when any stream exists.
    pub default_stream_id: Option<String>,
    /// Caption tracks from the extract (no count cap); empty on
    /// the native fast path until N03 enrichment fills them.
    pub text_tracks: Vec<TextTrack>,
    /// Audio renditions (one per language, default first); empty without
    /// paired HLS audio. The choice stays per-viewer, never room state.
    pub audio_tracks: Vec<AudioTrack>,
    /// True for currently-live broadcasts.
    pub is_live: bool,
    /// Split-AV pairing for T20 (YouTube-style separate video/audio HLS).
    pub paired_hls: Option<PairedHls>,
    /// Upstream thumbnail image (Jellyfin `Images/Primary`), unminted. The
    /// mint step replaces it with a same-origin proxy URL before it is
    /// stored as the item's `thumbnailUrl`.
    pub thumbnail_url: Option<String>,
    /// Labels of subtitle tracks the resolver cannot serve as text (image
    /// subtitles such as PGS, VobSub or DVB). Listed, never burned in.
    pub unavailable_text_tracks: Vec<String>,
    /// Chapters the extractor reported, sorted and clamped to the duration
    /// (see `resolve::chapters`); empty when there are fewer than two.
    pub chapters: Vec<PlaylistChapter>,
    /// SponsorBlock segments (YouTube items; empty unless the base URL is
    /// configured and the fetch succeeded). See `sponsorblock`.
    pub sponsor_segments: Vec<SponsorSegment>,
}

/// True when `src` names an API key in its query (`ApiKey` or `api_key`,
/// any case). Such a URL is minted before it reaches a browser or a room.
#[must_use]
pub fn carries_api_key(src: &str) -> bool {
    url::Url::parse(src).is_ok_and(|url| {
        url.query_pairs().any(|(key, _)| {
            key.eq_ignore_ascii_case("apikey") || key.eq_ignore_ascii_case("api_key")
        })
    })
}

/// Why resolution failed (maps to `resolveUserMessage` call sites later).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ResolveFailure {
    /// SSRF gate rejected the input URL.
    #[error("URL blocked for security reasons: {0}")]
    SsrfBlocked(String),
    /// Progressive MPEG-TS / m2ts is not browser-playable.
    #[error("progressive MPEG-TS streams are not browser-playable; use HLS or mp4")]
    UnsupportedFormat,
    /// yt-dlp extract failed or yielded no playable streams.
    #[error("no playable streams found: {0}")]
    MetadataFailed(String),
    /// Upstream refused or could not serve the URL.
    #[error("media source unreachable: {0}")]
    SourceUnreachable(String),
}

/// True when `src` is a YouTube timedtext caption URL.
///
/// Timedtext serves no `Access-Control-Allow-Origin`, so browsers refuse
/// the raw upstream URL (CORS). The mint layer routes these through the
/// same-origin media proxy instead of leaving them raw on the wire.
#[must_use]
pub fn is_youtube_timedtext_url(src: &str) -> bool {
    let Ok(url) = url::Url::parse(src) else {
        return false;
    };
    if !matches!(url.scheme(), "http" | "https") {
        return false;
    }
    let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
    if host != "youtube.com" && !host.ends_with(".youtube.com") {
        return false;
    }
    url.path().starts_with("/api/timedtext")
}

/// Generate the paired master playlist text from source URLs (the mint layer
/// rewrites the children to proxy URLs before serving, S09). One
/// `EXT-X-MEDIA` alternate per audio rendition, default first.
#[must_use]
pub fn build_paired_master(videos: &[PairedVideo], audios: &[PairedAudio]) -> String {
    let mut out = String::from("#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-INDEPENDENT-SEGMENTS\n");
    let default_codec = audios.first().map_or_else(
        || {
            // Unreachable: callers only build masters with at least one audio.
            "mp4a.40.2".to_owned()
        },
        |a| a.codec.clone(),
    );
    for (index, audio) in audios.iter().enumerate() {
        let name = audio.label.replace('"', "'");
        let name = if name.trim().is_empty() {
            "Audio".to_owned()
        } else {
            name
        };
        let language = audio
            .language
            .as_deref()
            .map_or_default(|l| format!(",LANGUAGE=\"{l}\""));
        let default = if index == 0 { "YES" } else { "NO" };
        let _ = writeln!(
            out,
            "#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"audio\",NAME=\"{name}\"{language},DEFAULT={default},AUTOSELECT=YES,URI=\"{}\"",
            audio.src
        );
    }
    let mut ordered: Vec<&PairedVideo> = videos.iter().collect();
    ordered.sort_by_key(|v| std::cmp::Reverse(v.height));
    for video in ordered {
        let resolution = match video.width {
            Some(width) if width > 0 => format!(",RESOLUTION={width}x{}", video.height),
            _ => String::new(),
        };
        let _ = writeln!(
            out,
            "#EXT-X-STREAM-INF:BANDWIDTH={}{resolution},CODECS=\"{},{}\",AUDIO=\"audio\"\n{}",
            video.bandwidth, video.codec, default_codec, video.src
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn youtube_timedtext_detection() {
        assert!(is_youtube_timedtext_url(
            "https://www.youtube.com/api/timedtext?v=abc&lang=en&fmt=vtt"
        ));
        assert!(is_youtube_timedtext_url(
            "https://youtube.com/api/timedtext?v=abc&lang=en&fmt=vtt"
        ));
        assert!(!is_youtube_timedtext_url(
            "https://www.youtube.com/watch?v=abc"
        ));
        assert!(!is_youtube_timedtext_url("https://cdn.example/en.vtt"));
        assert!(!is_youtube_timedtext_url(
            "https://notyoutube.com/api/timedtext?lang=en"
        ));
        assert!(!is_youtube_timedtext_url(
            "https://youtube.com.evil.example/api/timedtext?lang=en"
        ));
        assert!(!is_youtube_timedtext_url(
            "ftp://www.youtube.com/api/timedtext?lang=en"
        ));
        assert!(!is_youtube_timedtext_url("not a url"));
    }
}
