//! Split-AV HLS pairing.
//!
//! YouTube serves separate single-track HLS playlists (no muxed master), so
//! one H.264 video rung per height is paired with every AAC audio rendition
//! in a generated master. The default
//! (original-language, else first) rendition is the `DEFAULT=YES` alternate;
//! the player switches the rest per-viewer via hls.js, so room playback
//! state never changes.
//!
//! The generated master is returned as content for proxy-token minting
//!; pairing returns source URLs and the plan, not tokens.

use super::audio_tracks::ordered_pairable_audio;
use super::ladder::Selectable;
use crate::ytdlp::FormatInfo;

pub use crate::model::{PairedAudio, PairedHls, PairedVideo, build_paired_master};
use bakawatch_schema::room::MediaStream;

/// Default audio codec when yt-dlp reports no audio codec.
const DEFAULT_AUDIO_CODEC: &str = "mp4a.40.2";

/// True for an explicit yt-dlp `none` codec marker. The Rust yt-dlp crate
/// normalizes `"none"` to `None` on deserialize, so absence counts as
/// missing too (see [`is_missing_codec`]).
fn is_none_codec(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.eq_ignore_ascii_case("none") || v.eq_ignore_ascii_case("null"))
}

/// True when no usable codec is reported: explicitly `none`, or absent.
fn is_missing_codec(value: Option<&str>) -> bool {
    value.is_none() || is_none_codec(value)
}

/// Child URLs are quoted into the generated master: reject anything that
/// would break the quoted attribute (mirrors `assertQuotable`).
fn is_safe_playlist_url(url: &str) -> bool {
    !url.bytes().any(|b| b == b'"' || b == b'\r' || b == b'\n')
}

/// Pick one H.264 rung per height plus every AAC audio rendition, default
/// (original-language, else first) first. `video_language` is the extract's
/// original language (`Video::language`). Returns `None` unless both video
/// and audio exist (mirrors `pickPairedHls`).
#[must_use]
pub fn pick_paired_hls(
    formats: &[FormatInfo],
    cap_height: u32,
    video_language: Option<&str>,
) -> Option<PairedHls> {
    let mut by_height: std::collections::BTreeMap<u32, PairedVideo> =
        std::collections::BTreeMap::default();

    for format in formats {
        if let Some(rung) = format.to_video_rung(cap_height) {
            // Highest bitrate wins per height; bitrate is unavailable on
            // `FormatInfo`, so the first (yt-dlp-preferred) rung wins.
            by_height.entry(rung.height).or_insert(rung);
        }
    }

    let audios: Vec<PairedAudio> = ordered_pairable_audio(formats, video_language)
        .into_iter()
        .filter_map(FormatInfo::to_audio)
        .collect();
    if audios.is_empty() || by_height.is_empty() {
        return None;
    }
    let mut videos: Vec<PairedVideo> = by_height.into_values().collect();
    videos.sort_by_key(|v| std::cmp::Reverse(v.height));
    let master_playlist = build_paired_master(&videos, &audios);
    Some(PairedHls {
        videos,
        audios,
        master_playlist,
    })
}

impl FormatInfo {
    fn is_hls_format(&self) -> bool {
        if self.ext.eq_ignore_ascii_case("m3u8") {
            return true;
        }
        self.url
            .as_deref()
            .is_some_and(|url| url.to_ascii_lowercase().contains(".m3u8"))
    }
}

impl FormatInfo {
    fn to_audio(&self) -> Option<PairedAudio> {
        if !self.is_pairable_audio() {
            return None;
        }
        let url = self.url.as_deref()?;
        let codec = match self.audio_codec.as_deref() {
            // YouTube itag 233/234 report no audio codec: AAC renditions.
            None => DEFAULT_AUDIO_CODEC.to_owned(),
            Some(acodec) if acodec.to_ascii_lowercase().starts_with("mp4a") => acodec.to_owned(),
            // Explicit `none`, opus, …: not a pairable AAC track.
            Some(_) => return None,
        };
        let label = self
            .format_note
            .as_deref()
            .map(|note| note.split(" - ").next().unwrap_or_default().trim())
            .filter(|s| !s.is_empty())
            .or(self.language.as_deref())
            .unwrap_or("Audio")
            .chars()
            .take(64)
            .collect();
        Some(PairedAudio {
            id: self.format_id.clone(),
            src: url.to_owned(),
            codec,
            language: self.language.clone(),
            label,
        })
    }
}

impl PairedHls {
    /// Pre-mint playable for a paired master: the anchor child URL (first video
    /// rung, else the default audio rendition) plus the Auto stream that points
    /// at it. The resolver has no token store, so it returns source URLs; media proxy
    /// anchors the synthetic token at the anchor child and the served master
    /// replaces this URL at mint time.
    #[must_use]
    pub fn paired_anchor(&self) -> (String, MediaStream) {
        let anchor = self
            .videos
            .first()
            .map(|v| v.src.clone())
            .or_else(|| self.audios.first().map(|a| a.src.clone()))
            .unwrap_or_default();
        let auto = MediaStream {
            id: "auto".to_owned(),
            src: anchor.clone(),
            height: None,
            label: "Auto".to_owned(),
            codecs: None,
            adaptive: true,
        };
        (anchor, auto)
    }
}

impl Selectable {
    /// Fold a paired master into the ladder result (pre-mint): the Auto entry
    /// for the anchor child leads, ladder rungs follow, and the anchor child URL
    /// is the playable URL. media proxy anchors the synthetic token at the anchor and
    /// serves the master instead.
    #[must_use]
    pub fn apply_paired_master(
        self,
        paired: &PairedHls,
    ) -> (String, Vec<MediaStream>, Option<String>) {
        let (anchor, auto) = paired.paired_anchor();
        let mut streams = Vec::with_capacity(self.streams.len() + 1);
        streams.push(auto);
        streams.extend(self.streams);
        (anchor, streams, Some("auto".to_owned()))
    }
}

impl FormatInfo {
    fn to_video_rung(&self, cap_height: u32) -> Option<PairedVideo> {
        let url = self.url.as_deref()?;
        if !self.is_hls_format() || !is_safe_playlist_url(url) {
            return None;
        }
        // Video-only: no usable audio codec (explicit `none` arrives as `None`).
        if !is_missing_codec(self.audio_codec.as_deref()) {
            return None;
        }
        let vcodec = self.video_codec.as_deref()?;
        if !vcodec.to_ascii_lowercase().starts_with("avc1.") {
            return None;
        }
        let height = self.height?;
        if height == 0 || height > cap_height {
            return None;
        }
        Some(PairedVideo {
            id: self.format_id.clone(),
            src: url.to_owned(),
            height,
            width: self.width,
            bandwidth: 1,
            codec: vcodec.to_owned(),
        })
    }
}
