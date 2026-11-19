//! Split-AV HLS pairing (T19, PLAN §2.5).
//!
//! YouTube serves separate single-track HLS playlists (no muxed master), so
//! one H.264 video rung per height is paired with every AAC audio rendition
//! in a generated master (mirrors the old `hls-pairing.ts`). The default
//! (original-language, else first) rendition is the `DEFAULT=YES` alternate;
//! the player switches the rest per-viewer via hls.js, so room playback
//! state never changes. Parsing uses `m3u8-rs`; nothing here is handrolled.
//!
//! The generated master is returned as content for T20 (proxy-token minting);
//! this ticket returns source URLs and the plan, not tokens.

use super::audio_tracks::{is_pairable_audio, ordered_pairable_audio};
use super::ladder::Selectable;
use crate::media::resolve::MediaStream;
use crate::media::ytdlp::FormatInfo;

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

fn is_hls_format(format: &FormatInfo) -> bool {
    if format.ext.eq_ignore_ascii_case("m3u8") {
        return true;
    }
    format
        .url
        .as_deref()
        .is_some_and(|url| url.to_ascii_lowercase().contains(".m3u8"))
}

/// Child URLs are quoted into the generated master: reject anything that
/// would break the quoted attribute (mirrors `assertQuotable`).
fn is_safe_playlist_url(url: &str) -> bool {
    !url.bytes().any(|b| b == b'"' || b == b'\r' || b == b'\n')
}

fn to_video_rung(format: &FormatInfo, cap_height: u32) -> Option<PairedVideo> {
    let url = format.url.as_deref()?;
    if !is_hls_format(format) || !is_safe_playlist_url(url) {
        return None;
    }
    // Video-only: no usable audio codec (explicit `none` arrives as `None`).
    if !is_missing_codec(format.audio_codec.as_deref()) {
        return None;
    }
    let vcodec = format.video_codec.as_deref()?;
    if !vcodec.to_ascii_lowercase().starts_with("avc1.") {
        return None;
    }
    let height = format.height?;
    if height == 0 || height > cap_height {
        return None;
    }
    Some(PairedVideo {
        id: format.format_id.clone(),
        src: url.to_owned(),
        height,
        width: format.width,
        bandwidth: 1,
        codec: vcodec.to_owned(),
    })
}

fn to_audio(format: &FormatInfo) -> Option<PairedAudio> {
    if !is_pairable_audio(format) {
        return None;
    }
    let url = format.url.as_deref()?;
    let codec = match format.audio_codec.as_deref() {
        // YouTube itag 233/234 report no audio codec: AAC renditions.
        None => DEFAULT_AUDIO_CODEC.to_owned(),
        Some(acodec) if acodec.to_ascii_lowercase().starts_with("mp4a") => acodec.to_owned(),
        // Explicit `none`, opus, …: not a pairable AAC track.
        Some(_) => return None,
    };
    let label = format
        .format_note
        .as_deref()
        .map(|note| note.split(" - ").next().unwrap_or_default().trim())
        .filter(|s| !s.is_empty())
        .or(format.language.as_deref())
        .unwrap_or("Audio")
        .chars()
        .take(64)
        .collect();
    Some(PairedAudio {
        id: format.format_id.clone(),
        src: url.to_owned(),
        codec,
        language: format.language.clone(),
        label,
    })
}

/// Pick one H.264 rung per height plus every AAC audio rendition, default
/// (original-language, else first) first. `video_language` is the extract's
/// original language (`Video::language`). Returns `None` unless both video
/// and audio exist (mirrors `pickPairedHls`).
pub fn pick_paired_hls(
    formats: &[FormatInfo],
    cap_height: u32,
    video_language: Option<&str>,
) -> Option<PairedHls> {
    let mut by_height: std::collections::BTreeMap<u32, PairedVideo> = Default::default();

    for format in formats {
        if let Some(rung) = to_video_rung(format, cap_height) {
            // Highest bitrate wins per height; bitrate is unavailable on
            // `FormatInfo`, so the first (yt-dlp-preferred) rung wins.
            by_height.entry(rung.height).or_insert(rung);
        }
    }

    let audios: Vec<PairedAudio> = ordered_pairable_audio(formats, video_language)
        .into_iter()
        .filter_map(to_audio)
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

/// Generate the paired master playlist text from source URLs (the mint layer
/// rewrites the children to proxy URLs before serving, S09). One
/// `EXT-X-MEDIA` alternate per audio rendition, default first.
#[must_use]
pub fn build_paired_master(videos: &[PairedVideo], audios: &[PairedAudio]) -> String {
    let mut out = String::from("#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-INDEPENDENT-SEGMENTS\n");
    let default_codec = audios.first().map(|a| a.codec.clone()).unwrap_or_else(|| {
        // Unreachable: callers only build masters with at least one audio.
        DEFAULT_AUDIO_CODEC.to_owned()
    });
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
            .map(|l| format!(",LANGUAGE=\"{l}\""))
            .unwrap_or_default();
        let default = if index == 0 { "YES" } else { "NO" };
        out.push_str(&format!(
            "#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"audio\",NAME=\"{name}\"{language},DEFAULT={default},AUTOSELECT=YES,URI=\"{}\"\n",
            audio.src
        ));
    }
    let mut ordered: Vec<&PairedVideo> = videos.iter().collect();
    ordered.sort_by_key(|v| std::cmp::Reverse(v.height));
    for video in ordered {
        let resolution = match video.width {
            Some(width) if width > 0 => format!(",RESOLUTION={width}x{}", video.height),
            _ => String::new(),
        };
        out.push_str(&format!(
            "#EXT-X-STREAM-INF:BANDWIDTH={}{resolution},CODECS=\"{},{}\",AUDIO=\"audio\"\n{}\n",
            video.bandwidth, video.codec, default_codec, video.src
        ));
    }
    out
}

/// Pre-mint playable for a paired master: the anchor child URL (first video
/// rung, else the default audio rendition) plus the Auto stream that points
/// at it. The resolver has no token store, so it returns source URLs; T20
/// anchors the synthetic token at the anchor child and the served master
/// replaces this URL at mint time.
#[must_use]
pub fn paired_anchor(paired: &PairedHls) -> (String, MediaStream) {
    let anchor = paired
        .videos
        .first()
        .map(|v| v.src.clone())
        .or_else(|| paired.audios.first().map(|a| a.src.clone()))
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

/// Fold a paired master into the ladder result (pre-mint): the Auto entry
/// for the anchor child leads, ladder rungs follow, and the anchor child URL
/// is the playable URL. T20 anchors the synthetic token at the anchor and
/// serves the master instead.
#[must_use]
pub fn apply_paired_master(
    selected: Selectable,
    paired: &PairedHls,
) -> (String, Vec<MediaStream>, Option<String>) {
    let (anchor, auto) = paired_anchor(paired);
    let mut streams = Vec::with_capacity(selected.streams.len() + 1);
    streams.push(auto);
    streams.extend(selected.streams);
    (anchor, streams, Some("auto".to_owned()))
}

/// One variant parsed from a master playlist (via `m3u8-rs`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MasterVariant {
    /// Variant playlist URI as listed in the master.
    pub uri: String,
    /// Frame height in px, when the variant declares a resolution.
    pub height: Option<u64>,
    /// Declared bandwidth.
    pub bandwidth: u64,
    /// CODECS attribute, when present.
    pub codecs: Option<String>,
}

/// Parse errors from [`parse_master_playlist`].
#[derive(Debug, thiserror::Error)]
pub enum HlsParseError {
    /// The bytes are not a parseable master playlist.
    #[error("not a parseable HLS master playlist")]
    NotMaster,
}

/// Parse an HLS master playlist with `m3u8-rs` (no handrolled parsing).
pub fn parse_master_playlist(bytes: &[u8]) -> Result<Vec<MasterVariant>, HlsParseError> {
    let playlist =
        m3u8_rs::parse_master_playlist_res(bytes).map_err(|_| HlsParseError::NotMaster)?;
    // The crate parser is lenient: a media playlist parses as a master with
    // zero variants. That carries no renditions, so reject it as well.
    if playlist.variants.iter().all(|v| v.is_i_frame) {
        return Err(HlsParseError::NotMaster);
    }
    Ok(playlist
        .variants
        .into_iter()
        .filter(|v| !v.is_i_frame)
        .map(|v| MasterVariant {
            uri: v.uri,
            height: v.resolution.map(|r| r.height),
            bandwidth: v.bandwidth,
            codecs: v.codecs,
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn video_format(id: &str, height: u32) -> FormatInfo {
        FormatInfo {
            format_id: id.to_owned(),
            url: Some(format!("https://cdn.example/{id}.m3u8")),
            ext: "mp4".to_owned(),
            height: Some(height),
            width: Some(height * 16 / 9),
            video_codec: Some("avc1.640028".to_owned()),
            audio_codec: Some("none".to_owned()),
            filesize: None,
            language: None,
            format_note: None,
            audio_is_default: false,
        }
    }

    fn audio_format(id: &str) -> FormatInfo {
        FormatInfo {
            format_id: id.to_owned(),
            url: Some(format!("https://cdn.example/{id}.m3u8")),
            ext: "mp4".to_owned(),
            height: None,
            width: None,
            video_codec: Some("none".to_owned()),
            audio_codec: Some("mp4a.40.2".to_owned()),
            filesize: None,
            language: None,
            format_note: None,
            audio_is_default: false,
        }
    }

    #[test]
    fn pairs_video_ladder_with_audio() {
        let formats = vec![
            video_format("v360", 360),
            video_format("v720", 720),
            audio_format("a"),
        ];
        let paired = pick_paired_hls(&formats, 1080, None).expect("pairs");
        assert_eq!(paired.videos.len(), 2);
        assert_eq!(paired.videos[0].height, 720);
        assert_eq!(paired.audios.len(), 1);
        assert_eq!(paired.audios[0].id, "a");
        assert!(paired.master_playlist.contains("#EXT-X-STREAM-INF"));
        assert!(paired.master_playlist.contains("GROUP-ID=\"audio\""));
    }

    #[test]
    fn no_audio_means_no_pairing() {
        assert!(pick_paired_hls(&[video_format("v720", 720)], 1080, None).is_none());
    }

    #[test]
    fn cap_applies_to_paired_rungs() {
        let formats = vec![
            video_format("v720", 720),
            video_format("v1440", 1440),
            audio_format("a"),
        ];
        let paired = pick_paired_hls(&formats, 1080, None).expect("pairs");
        assert!(paired.videos.iter().all(|v| v.height <= 1080));
    }

    #[test]
    fn parses_fixture_master_playlist() {
        let bytes = include_bytes!("../../../tests/fixtures/youtube_paired_master.m3u8");
        let variants = parse_master_playlist(bytes).expect("fixture parses");
        assert_eq!(variants.len(), 3);
        let heights: Vec<Option<u64>> = variants.iter().map(|v| v.height).collect();
        assert!(heights.contains(&Some(360)));
        assert!(heights.contains(&Some(720)));
    }

    #[test]
    fn rejects_media_playlist_as_master() {
        let media = b"#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXTINF:6.0,\nseg.ts\n#EXT-X-ENDLIST\n";
        assert!(parse_master_playlist(media).is_err());
    }
}
