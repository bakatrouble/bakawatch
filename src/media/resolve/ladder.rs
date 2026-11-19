//! Selectable-stream ladder (T19, PLAN §2.4).
//!
//! Heights are capped by [`PLAYBACK_MAX_HEIGHT`] (1080, parity with the old
//! `policy.ts:8-11`). The same constant drives [`ytdlp_format_args`], so the
//! yt-dlp `-f`/`-S` selection and the ladder can never disagree.
//!
//! The format-args builder lives here, not in `src/media/ytdlp`: the ladder
//! cap ([`PLAYBACK_MAX_HEIGHT`]) drives both the `-f`/`-S` selection and the
//! rung filter, so the two can never disagree. T16 applies the selection
//! args per extract on a cloned downloader (the crate takes args at builder
//! time only, but `Downloader` is `Clone` + `set_args`, so per-extract
//! application is race-free).

use crate::media::resolve::MediaStream;
use crate::media::ytdlp::FormatInfo;

/// Cap for the selectable ladder and the yt-dlp format/sort target.
/// PLAN §2.4: keep 1080 for v1; raising it needs new rungs + relay bandwidth.
pub const PLAYBACK_MAX_HEIGHT: u32 = 1080;

/// Ladder rungs kept from the old app (`PLAYBACK_LADDER_HEIGHTS`).
pub const LADDER_HEIGHTS: [u32; 4] = [360, 480, 720, 1080];

/// yt-dlp selection flags (no `--dump-single-json`, no URL): the per-extract
/// args T16 applies on its cloned downloader. Kept separate from
/// [`ytdlp_format_args`] because the crate appends the dump flag and the URL
/// itself; passing them inside the args would duplicate the URL positionally.
#[must_use]
pub fn ytdlp_selection_args(max_height: u32) -> Vec<String> {
    vec![
        "--no-playlist".to_owned(),
        "--no-check-formats".to_owned(),
        "-f".to_owned(),
        format!("bestvideo*[height<={max_height}]+bestaudio/best[height<={max_height}]/best"),
        "-S".to_owned(),
        // Codec preference before +size: with +size first, yt-dlp picks the
        // smallest 1080p file (AV1), which many browsers render as black video.
        format!("res:{max_height},codec:h264:vp9:av01,acodec:mp4a:opus,+size,+br"),
    ]
}

/// yt-dlp dump args mirroring the old `derivedYtDlpDumpArgs` (`policy.ts:71`).
/// The caller appends nothing: `source_url` is already included last.
#[must_use]
pub fn ytdlp_format_args(source_url: &str, max_height: u32) -> Vec<String> {
    let mut args = ytdlp_selection_args(max_height);
    args.push("--dump-single-json".to_owned());
    args.push(source_url.to_owned());
    args
}

/// True for an explicit yt-dlp `none` codec marker (case-insensitive).
/// The Rust yt-dlp crate normalizes `"none"` to `None` on deserialize
/// (`json_none`), so production single-track formats arrive as `None`;
/// test fakes may still carry the literal marker. Both spellings are
/// unplayable for the track they describe.
fn is_none_codec(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.eq_ignore_ascii_case("none") || v.eq_ignore_ascii_case("null"))
}

/// True when no usable codec is reported: explicitly `none`, or absent.
/// Absence counts because of the crate's `"none"` → `None` normalization.
fn is_missing_codec(value: Option<&str>) -> bool {
    value.is_none() || is_none_codec(value)
}

/// True when the stream URL is an HLS/DASH manifest, not a progressive file.
fn is_adaptive_url(url: &str, ext: &str) -> bool {
    if ext.eq_ignore_ascii_case("m3u8") || ext.eq_ignore_ascii_case("mpd") {
        return true;
    }
    let lower = url.to_ascii_lowercase();
    lower.contains(".m3u8") || lower.contains(".mpd")
}

/// Nearest ladder rung at or below `cap` for a source height.
fn nearest_rung(height: u32, cap: u32) -> Option<u32> {
    LADDER_HEIGHTS
        .iter()
        .copied()
        .filter(|rung| *rung <= cap)
        .min_by_key(|rung| rung.abs_diff(height))
}

/// Combined `vcodec/acodec` display string for a ladder stream.
fn codecs_label(format: &FormatInfo) -> Option<String> {
    match (&format.video_codec, &format.audio_codec) {
        (Some(v), Some(a)) => Some(format!("{v},{a}")),
        (Some(v), None) => Some(v.clone()),
        (None, Some(a)) => Some(a.clone()),
        (None, None) => None,
    }
}

/// Result of ladder selection: bounded streams plus the default pick.
pub struct Selectable {
    /// Bounded ladder (`Auto` adaptive first when present, then by height).
    pub streams: Vec<MediaStream>,
    /// Id of the default stream, when any stream exists.
    pub default_id: Option<String>,
    /// Default stream src, else the fallback playable URL.
    pub playable_url: String,
}

/// Build the bounded selectable ladder from yt-dlp formats.
///
/// * Formats above `cap_height` are dropped.
/// * Formats with an explicit `none` video or audio codec are skipped here
///   (split-AV HLS is handled by `paired_hls`, mirroring `hls-pairing.ts`).
/// * At most one adaptive entry (`Auto`); one entry per ladder rung.
pub fn build_selectable(
    formats: &[FormatInfo],
    fallback_playable_url: &str,
    cap_height: u32,
) -> Selectable {
    let mut adaptive: Option<MediaStream> = None;
    let mut by_height: std::collections::BTreeMap<u32, MediaStream> = Default::default();
    let mut seen_src: std::collections::HashSet<&str> = Default::default();

    for format in formats {
        let Some(url) = format.url.as_deref() else {
            continue;
        };
        if url.is_empty() || !seen_src.insert(url) {
            continue;
        }
        // Explicit "none" on either track: not a muxed stream.
        if is_none_codec(format.video_codec.as_deref())
            || is_none_codec(format.audio_codec.as_deref())
        {
            continue;
        }
        if is_adaptive_url(url, &format.ext) {
            // Single-track HLS/DASH media playlists are never the Auto
            // stream: audio-only plays black video (YouTube itag 233/234),
            // video-only plays silent. The crate reports both spellings as
            // absent, so absence disqualifies here (explicit `none` never
            // reaches this branch: it is skipped above). True master
            // manifests (`ext` m3u8/mpd) carry no codec metadata and still
            // pass, as does a master-shaped manifest with only the video
            // codec known (muxed master with omitted `acodec`, the same
            // leniency the progressive branch gives ARD-style MP4s).
            let video_missing = is_missing_codec(format.video_codec.as_deref());
            let audio_missing = is_missing_codec(format.audio_codec.as_deref());
            let master_shaped =
                format.ext.eq_ignore_ascii_case("m3u8") || format.ext.eq_ignore_ascii_case("mpd");
            let single_track = (video_missing && !audio_missing)
                || (!video_missing && audio_missing && !master_shaped)
                || (video_missing && audio_missing && !master_shaped);
            if single_track {
                continue;
            }
            let candidate = MediaStream {
                id: "auto".to_owned(),
                src: url.to_owned(),
                height: None,
                label: "Auto".to_owned(),
                codecs: None,
                adaptive: true,
            };
            // Prefer the manifest yt-dlp itself picked as top-level.
            let better = match &adaptive {
                None => true,
                Some(current) => {
                    current.src != fallback_playable_url && url == fallback_playable_url
                }
            };
            if better {
                adaptive = Some(candidate);
            }
            continue;
        }
        let Some(height) = format.height else {
            continue;
        };
        if height > cap_height {
            continue;
        }
        let Some(rung) = nearest_rung(height, cap_height) else {
            continue;
        };
        let candidate = MediaStream {
            id: format.format_id.clone(),
            src: url.to_owned(),
            height: Some(height),
            label: format!("{rung}p"),
            codecs: codecs_label(format),
            adaptive: false,
        };
        // Keep the taller source per rung.
        let keep = match by_height.get(&rung) {
            None => true,
            Some(current) => candidate.height > current.height,
        };
        if keep {
            by_height.insert(rung, candidate);
        }
    }

    let mut streams = Vec::new();
    if let Some(auto) = adaptive {
        streams.push(auto);
    }
    streams.extend(by_height.into_values());

    if streams.is_empty() && !fallback_playable_url.is_empty() {
        streams.push(MediaStream {
            id: "default".to_owned(),
            src: fallback_playable_url.to_owned(),
            height: None,
            label: "Default".to_owned(),
            codecs: None,
            adaptive: fallback_playable_url.to_ascii_lowercase().contains(".m3u8"),
        });
    }

    let default_id = streams.first().map(|s| s.id.clone());
    let playable_url = streams
        .first()
        .map(|s| s.src.clone())
        .unwrap_or_else(|| fallback_playable_url.to_owned());
    Selectable {
        streams,
        default_id,
        playable_url,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn format(id: &str, url: &str, height: Option<u32>) -> FormatInfo {
        FormatInfo {
            format_id: id.to_owned(),
            url: Some(url.to_owned()),
            ext: "mp4".to_owned(),
            height,
            width: None,
            video_codec: Some("avc1.640028".to_owned()),
            audio_codec: Some("mp4a.40.2".to_owned()),
            filesize: None,
            language: None,
            format_note: None,
            audio_is_default: false,
        }
    }

    #[test]
    fn format_args_use_cap_in_format_and_sort() {
        let args = ytdlp_format_args("https://example.com/v", PLAYBACK_MAX_HEIGHT);
        let joined = args.join(" ");
        assert!(joined.contains("bestvideo*[height<=1080]+bestaudio/best[height<=1080]/best"));
        assert!(joined.contains("res:1080,codec:h264:vp9:av01,acodec:mp4a:opus,+size,+br"));
        assert!(joined.contains("--no-playlist"));
        assert!(args.last().unwrap().ends_with("/v"));
    }

    #[test]
    fn ladder_caps_at_1080() {
        let formats = vec![
            format("h360", "https://cdn.example/360.mp4", Some(360)),
            format("h720", "https://cdn.example/720.mp4", Some(720)),
            format("h1080", "https://cdn.example/1080.mp4", Some(1080)),
            format("h1440", "https://cdn.example/1440.mp4", Some(1440)),
            format("h2160", "https://cdn.example/2160.mp4", Some(2160)),
        ];
        let selected = build_selectable(&formats, "https://cdn.example/720.mp4", 1080);
        let heights: Vec<Option<u32>> = selected.streams.iter().map(|s| s.height).collect();
        assert!(!heights.contains(&Some(1440)));
        assert!(
            selected
                .streams
                .iter()
                .all(|s| s.height.unwrap_or(0) <= 1080)
        );
        assert_eq!(selected.streams.len(), 3);
    }

    #[test]
    fn split_av_formats_are_skipped_for_paired_hls() {
        let mut video_only = format("v", "https://cdn.example/v.m3u8", Some(720));
        video_only.audio_codec = Some("none".to_owned());
        let mut audio_only = format("a", "https://cdn.example/a.m3u8", None);
        audio_only.video_codec = Some("none".to_owned());
        let selected = build_selectable(&[video_only, audio_only], "", 1080);
        assert!(selected.streams.is_empty());
    }

    #[test]
    fn adaptive_manifest_becomes_auto_default() {
        let mut manifest = format("m", "https://cdn.example/master.m3u8", None);
        manifest.ext = "m3u8".to_owned();
        let progressive = format("p", "https://cdn.example/720.mp4", Some(720));
        let selected = build_selectable(
            &[progressive, manifest],
            "https://cdn.example/master.m3u8",
            1080,
        );
        assert_eq!(selected.default_id.as_deref(), Some("auto"));
        assert!(selected.streams.first().unwrap().adaptive);
    }
}
