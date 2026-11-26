//! Selectable-stream ladder (T19).
//!
//! Heights are capped by [`PLAYBACK_MAX_HEIGHT`] (1080). The same constant drives [`ytdlp_format_args`], so the
//! yt-dlp `-f`/`-S` selection and the ladder can never disagree.
//!
//! The format-args builder lives here, not in [`ytdlp`](crate::ytdlp): the ladder
//! cap ([`PLAYBACK_MAX_HEIGHT`]) drives both the `-f`/`-S` selection and the
//! rung filter, so the two can never disagree. T16 applies the selection
//! args per extract on a cloned downloader (the crate takes args at builder
//! time only, but `Downloader` is `Clone` + `set_args`, so per-extract
//! application is race-free).

use crate::ytdlp::FormatInfo;
use bakawatch_schema::room::MediaStream;

/// Cap for the selectable ladder and the yt-dlp format/sort target:
/// 1080; raising it needs new rungs + relay bandwidth.
pub const PLAYBACK_MAX_HEIGHT: u32 = 1080;

/// Selectable ladder rungs (px heights).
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

/// yt-dlp dump args.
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
#[must_use]
pub fn build_selectable(
    formats: &[FormatInfo],
    fallback_playable_url: &str,
    cap_height: u32,
) -> Selectable {
    let mut adaptive: Option<MediaStream> = None;
    let mut by_height: std::collections::BTreeMap<u32, MediaStream> =
        std::collections::BTreeMap::default();
    let mut seen_src: std::collections::HashSet<&str> = std::collections::HashSet::default();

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
            let single_track =
                (video_missing && !audio_missing) || (audio_missing && !master_shaped);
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
        .map_or_else(|| fallback_playable_url.to_owned(), |s| s.src.clone());
    Selectable {
        streams,
        default_id,
        playable_url,
    }
}
