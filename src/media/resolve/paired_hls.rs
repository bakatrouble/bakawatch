//! Split-AV HLS pairing (T19, PLAN §2.5).
//!
//! YouTube serves separate single-track HLS playlists (no muxed master), so
//! one H.264 video rung per height is paired with one AAC audio playlist in a
//! generated master (mirrors the old `hls-pairing.ts`). Parsing uses the
//! `m3u8-rs` crate; nothing here is handrolled.
//!
//! The generated master is returned as content for T20 (proxy-token minting);
//! this ticket returns source URLs and the plan, not tokens.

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

/// The shared AAC audio-only HLS playlist.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairedAudio {
    /// yt-dlp `format_id`.
    pub id: String,
    /// Source playlist URL (unminted; T20 proxies it).
    pub src: String,
    /// Audio codec string.
    pub codec: String,
}

/// A video ladder plus its audio track, with the generated master content.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairedHls {
    /// One rung per height, tallest first.
    pub videos: Vec<PairedVideo>,
    /// The shared audio playlist.
    pub audio: PairedAudio,
    /// Generated master playlist (T20 serves/mints this).
    pub master_playlist: String,
}

/// Default audio codec when yt-dlp reports no audio codec.
const DEFAULT_AUDIO_CODEC: &str = "mp4a.40.2";

fn is_hls_url(url: &str) -> bool {
    url.to_ascii_lowercase().contains(".m3u8")
}

fn to_video_rung(format: &FormatInfo, cap_height: u32) -> Option<PairedVideo> {
    let url = format.url.as_deref()?;
    if !is_hls_url(url) {
        return None;
    }
    if format.audio_codec.as_deref() != Some("none") {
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
    let url = format.url.as_deref()?;
    if !is_hls_url(url) {
        return None;
    }
    if format.video_codec.as_deref() != Some("none") {
        return None;
    }
    if let Some(acodec) = format.audio_codec.as_deref()
        && !acodec.to_ascii_lowercase().starts_with("mp4a")
    {
        return None;
    }
    Some(PairedAudio {
        id: format.format_id.clone(),
        src: url.to_owned(),
        codec: format
            .audio_codec
            .clone()
            .unwrap_or_else(|| DEFAULT_AUDIO_CODEC.to_owned()),
    })
}

/// Pick one H.264 rung per height plus the best AAC audio playlist.
/// Returns `None` unless both exist (mirrors `pickPairedHls`).
pub fn pick_paired_hls(formats: &[FormatInfo], cap_height: u32) -> Option<PairedHls> {
    let mut by_height: std::collections::BTreeMap<u32, PairedVideo> = Default::default();
    let mut audio: Option<PairedAudio> = None;

    for format in formats {
        if let Some(rung) = to_video_rung(format, cap_height) {
            // Highest bitrate wins per height; bitrate is unavailable on
            // `FormatInfo`, so the first (yt-dlp-preferred) rung wins.
            by_height.entry(rung.height).or_insert(rung);
            continue;
        }
        if audio.is_none()
            && let Some(track) = to_audio(format)
        {
            audio = Some(track);
        }
    }

    let (Some(audio), false) = (audio, by_height.is_empty()) else {
        return None;
    };
    let mut videos: Vec<PairedVideo> = by_height.into_values().collect();
    videos.sort_by_key(|v| std::cmp::Reverse(v.height));
    let master_playlist = build_paired_master(&videos, &audio);
    Some(PairedHls {
        videos,
        audio,
        master_playlist,
    })
}

/// Generate the paired master playlist text from source URLs (the mint layer
/// rewrites the children to proxy URLs before serving, S09).
#[must_use]
pub fn build_paired_master(videos: &[PairedVideo], audio: &PairedAudio) -> String {
    let mut out = String::from("#EXTM3U\n");
    out.push_str(&format!(
        "#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"audio\",NAME=\"Audio\",DEFAULT=YES,AUTOSELECT=YES,URI=\"{}\"\n",
        audio.src
    ));
    for video in videos {
        let resolution = match video.width {
            Some(width) => format!("{width}x{}", video.height),
            None => video.height.to_string(),
        };
        out.push_str(&format!(
            "#EXT-X-STREAM-INF:BANDWIDTH={},RESOLUTION={resolution},CODECS=\"{},\"audio\"\n{}\n",
            video.bandwidth, video.codec, video.src
        ));
    }
    out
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
        }
    }

    #[test]
    fn pairs_video_ladder_with_audio() {
        let formats = vec![
            video_format("v360", 360),
            video_format("v720", 720),
            audio_format("a"),
        ];
        let paired = pick_paired_hls(&formats, 1080).expect("pairs");
        assert_eq!(paired.videos.len(), 2);
        assert_eq!(paired.videos[0].height, 720);
        assert_eq!(paired.audio.id, "a");
        assert!(paired.master_playlist.contains("#EXT-X-STREAM-INF"));
        assert!(paired.master_playlist.contains("GROUP-ID=\"audio\""));
    }

    #[test]
    fn no_audio_means_no_pairing() {
        assert!(pick_paired_hls(&[video_format("v720", 720)], 1080).is_none());
    }

    #[test]
    fn cap_applies_to_paired_rungs() {
        let formats = vec![
            video_format("v720", 720),
            video_format("v1440", 1440),
            audio_format("a"),
        ];
        let paired = pick_paired_hls(&formats, 1080).expect("pairs");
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
