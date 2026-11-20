//! Remote media resolve pipeline (T19, PLAN §2.5).
//!
//! Order: SSRF gate → `.ts` reject → Jellyfin/Emby HLS shape → native
//! fast path → yt-dlp extract (T16) → ladder → paired HLS master → probe.
//!
//! Relay token minting is T20; native fast-path enrichment is N03
//! ([`enrich`], `YOUTUBE_CAPTION_ENRICH`).

pub mod audio_lang;
pub mod audio_tracks;
pub mod captions;
pub mod cors_probe;
pub mod enrich;
pub mod ladder;
pub mod paired_hls;
pub mod stream_plan;
pub mod track_order;

use serde::Serialize;

pub use self::audio_tracks::AudioTrack;
pub use self::captions::{TextTrack, TrackKind};

use self::cors_probe::{CorsProbe, ProbeTransport, Verdict};
use self::ladder::{PLAYBACK_MAX_HEIGHT, build_selectable, ytdlp_selection_args};
use self::paired_hls::{PairedHls, pick_paired_hls};
use self::stream_plan::plan;
use crate::media::url_safety::dns::DnsLookup;
use crate::media::url_safety::{AllowList, assert_public_http_url_resolved_with_allowlist};
use crate::media::ytdlp::{VideoInfo, YtDlp};

/// How the source is expected to play.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum PlaybackMode {
    /// Browser fetches the source URLs itself.
    Direct,
    /// Browser must go through our relay; T20 mints the proxy tokens.
    Relay,
}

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

/// Metadata fetch for one URL. `YtDlp` implements this; tests use a fake so
/// they never touch the network. The per-extract `format_args` come from
/// [`ytdlp_selection_args`] (capped by [`PLAYBACK_MAX_HEIGHT`]); T16 applies
/// them on a cloned downloader because the crate takes extra args at builder
/// time only.
pub trait Extractor {
    /// Extract metadata for `url` with the given yt-dlp selection args,
    /// or describe why it failed.
    fn extract(
        &self,
        url: &str,
        format_args: &[String],
    ) -> impl std::future::Future<Output = Result<VideoInfo, ExtractFailure>> + Send;
}

/// yt-dlp extract failure, as seen by the pipeline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractFailure(pub String);

impl Extractor for YtDlp {
    async fn extract(
        &self,
        url: &str,
        format_args: &[String],
    ) -> Result<VideoInfo, ExtractFailure> {
        let span = tracing::info_span!("ytdlp.extract", media_host = %crate::telemetry::redact("mediaUrl", url));
        let _guard = span.enter();
        match self.fetch_video_info(url, format_args).await {
            Ok(info) => {
                tracing::debug!(
                    outcome = "ok",
                    formats = info.formats.len(),
                    "ytdlp extract"
                );
                Ok(info)
            }
            Err(e) => {
                tracing::debug!(outcome = "failed", "ytdlp extract");
                Err(ExtractFailure(e.to_string()))
            }
        }
    }
}

/// Pipeline inputs. Lifetimes keep every dependency borrowed; nothing here
/// performs global env lookups.
pub struct ResolveInput<'a, E: Extractor, T: ProbeTransport> {
    /// URL to resolve.
    pub url: &'a str,
    /// Seed name used when the extractor reports no title.
    pub name: Option<&'a str>,
    /// `PROXY_ALLOW_PRIVATE_HOSTS` exemption list.
    pub allow: &'a AllowList,
    /// DNS for the SSRF re-resolve check. `Send + Sync` so the pipeline
    /// future stays `Send` and axum handlers can await it directly.
    pub dns: &'a (dyn DnsLookup + Send + Sync),
    /// yt-dlp extractor (T16) or a test fake.
    pub extractor: &'a E,
    /// CORS prober over `upstream_buffered_client()` or a test fake.
    pub cors: &'a CorsProbe<T>,
}

/// Native iframe providers (parity with old `player-utils.ts`).
const NATIVE_HOSTS: &[&str] = &[
    "youtube.com",
    "youtu.be",
    "youtube-nocookie.com",
    "vimeo.com",
];

/// Direct-play file extensions (parity with old `directMediaPattern`).
const DIRECT_EXTS: &[&str] = &[
    "mp4", "webm", "m3u8", "mpd", "mp3", "ogg", "wav", "flac", "m4a", "aac", "weba", "m4v", "mov",
    "ogv",
];

fn is_native_provider(raw_url: &str) -> bool {
    let Ok(url) = url::Url::parse(raw_url) else {
        return false;
    };
    let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
    NATIVE_HOSTS
        .iter()
        .any(|h| host == **h || host.ends_with(&format!(".{h}")))
}

fn has_direct_extension(raw_url: &str) -> bool {
    let path = raw_url
        .split(['?', '#'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let ext = path.rsplit('.').next().unwrap_or_default();
    DIRECT_EXTS.contains(&ext)
}

fn can_play_natively(raw_url: &str) -> bool {
    has_direct_extension(raw_url) || is_native_provider(raw_url)
}

/// Progressive MPEG-TS top-level playback (not HLS segments). Browsers cannot
/// play these (parity with old `jellyfin-emby-url.ts`).
fn is_unsupported_mpeg_ts(raw_url: &str) -> bool {
    let Ok(url) = url::Url::parse(raw_url) else {
        return false;
    };
    let path = url.path().to_ascii_lowercase();
    if path.contains(".m3u8") {
        return false;
    }
    if path.ends_with(".m2ts") || path.ends_with(".mts") || path.ends_with(".ts") {
        return true;
    }
    let container = url
        .query_pairs()
        .find(|(k, _)| k.eq_ignore_ascii_case("container"))
        .map(|(_, v)| v.to_ascii_lowercase())
        .unwrap_or_default();
    path.ends_with("/stream") && (container == "m2ts" || container == "ts" || container == "mpegts")
}

/// Heuristic Jellyfin/Emby playback path (parity with old `looksLike…`).
fn looks_like_jellyfin_emby(raw_url: &str) -> bool {
    let Ok(url) = url::Url::parse(raw_url) else {
        return false;
    };
    let path = url.path().to_ascii_lowercase();
    let has_videos = path.contains("/videos/") || path.contains("/audio/");
    if !has_videos {
        return false;
    }
    if path.contains(".m3u8") || path.ends_with("/main.m3u8") || path.ends_with("/master.m3u8") {
        return true;
    }
    url.query_pairs()
        .any(|(k, _)| k.eq_ignore_ascii_case("mediasourceid") || k.eq_ignore_ascii_case("api_key"))
}

/// Force browser-safe remux/transcode params on Jellyfin/Emby HLS URLs.
pub(crate) fn shape_jellyfin_emby(raw_url: &str) -> String {
    if !looks_like_jellyfin_emby(raw_url) {
        return raw_url.to_owned();
    }
    let Ok(mut url) = url::Url::parse(raw_url) else {
        return raw_url.to_owned();
    };
    for (key, value) in [
        ("VideoCodec", "h264"),
        ("AudioCodec", "aac"),
        ("SegmentContainer", "ts"),
    ] {
        let mut pairs: Vec<(String, String)> = url
            .query_pairs()
            .filter(|(k, _)| !k.eq_ignore_ascii_case(key))
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();
        pairs.push((key.to_owned(), value.to_owned()));
        url.query_pairs_mut().clear();
        for (k, v) in &pairs {
            url.query_pairs_mut().append_pair(k, v);
        }
    }
    url.to_string()
}

/// Run the PLAN §2.5 pipeline (network only via injected dependencies).
pub async fn resolve_media_source<E: Extractor, T: ProbeTransport>(
    input: ResolveInput<'_, E, T>,
) -> Result<ResolvedMedia, ResolveFailure> {
    let checked = assert_public_http_url_resolved_with_allowlist(input.url, input.dns, input.allow)
        .map_err(|e| ResolveFailure::SsrfBlocked(e.to_string()))?;
    let checked_url = checked.to_string();

    if is_unsupported_mpeg_ts(&checked_url) {
        return Err(ResolveFailure::UnsupportedFormat);
    }
    let shaped = shape_jellyfin_emby(&checked_url);

    let title_fallback = input.name.unwrap_or(input.url).to_owned();
    let native = can_play_natively(&shaped);
    // Native providers (YouTube, Vimeo) always resolve through yt-dlp; the
    // room's YouTube iframe option decides playback, not the resolver.
    let use_native_fast_path = native && !is_native_provider(&shaped);
    if use_native_fast_path {
        tracing::debug!(branch = "native", media_host = %crate::telemetry::redact("url", input.url), "media resolve");
        let stream = MediaStream {
            id: "default".to_owned(),
            src: shaped.clone(),
            height: None,
            label: "Default".to_owned(),
            codecs: None,
            adaptive: has_direct_extension(&shaped) && shaped.contains(".m3u8"),
        };
        return Ok(ResolvedMedia {
            source_url: input.url.to_owned(),
            playable_url: shaped.clone(),
            title: title_fallback,
            author: None,
            duration_secs: None,
            playback_mode: PlaybackMode::Direct,
            source_kind: SourceKind::Native,
            streams: vec![stream],
            default_stream_id: Some("default".to_owned()),
            text_tracks: Vec::new(),
            audio_tracks: Vec::new(),
            is_live: false,
            paired_hls: None,
        });
    }

    // The 1080 cap is enforced at extraction time: these selection args go
    // to the extractor, and the ladder below filters within the same bound.
    let format_args = ytdlp_selection_args(PLAYBACK_MAX_HEIGHT);
    let info = input
        .extractor
        .extract(&shaped, &format_args)
        .await
        .map_err(|e| ResolveFailure::MetadataFailed(e.0))?;

    let selected = build_selectable(&info.formats, &shaped, PLAYBACK_MAX_HEIGHT);
    let paired = pick_paired_hls(&info.formats, PLAYBACK_MAX_HEIGHT, info.language.as_deref());
    if selected.streams.is_empty() && paired.is_none() {
        return Err(ResolveFailure::MetadataFailed(
            "no playable streams were found for this URL".to_owned(),
        ));
    }

    // Split-AV (YouTube-style separate video/audio HLS): the paired master
    // is the playable stream, not the ladder leftover.
    let (playable_url, streams, default_stream_id) = match &paired {
        Some(paired) => paired_hls::apply_paired_master(selected, paired),
        None => (
            selected.playable_url.clone(),
            selected.streams,
            selected.default_id,
        ),
    };

    // Paired masters are relay-only (server fetches the child playlists), so
    // the browser-side CORS probe does not apply.
    let cors_allowed = match &paired {
        Some(_) => false,
        None => match input.cors.probe(&playable_url).await {
            Verdict::Allowed => true,
            Verdict::Blocked => false,
            Verdict::Unreachable => {
                return Err(ResolveFailure::SourceUnreachable(
                    "the media host refused or could not serve this URL".to_owned(),
                ));
            }
        },
    };
    let playback_mode = match &paired {
        Some(_) => PlaybackMode::Relay,
        None => plan(&playable_url, input.url, false, cors_allowed),
    };

    Ok(ResolvedMedia {
        source_url: input.url.to_owned(),
        playable_url,
        title: if info.title.trim().is_empty() {
            title_fallback
        } else {
            info.title.clone()
        },
        duration_secs: info.duration_secs.and_then(|d| u64::try_from(d).ok()),
        author: info.author.clone(),
        playback_mode,
        source_kind: SourceKind::Extracted,
        streams,
        default_stream_id,
        text_tracks: captions::build_text_tracks(&info.subtitles, info.language.as_deref()),
        audio_tracks: audio_tracks::build_audio_tracks(&info.formats, info.language.as_deref()),
        is_live: info.is_live,
        paired_hls: paired,
    })
}

#[cfg(test)]
mod tests;
