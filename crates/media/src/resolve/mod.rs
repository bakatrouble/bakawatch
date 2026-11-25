//! Remote media resolve pipeline (T19).
//!
//! Order: SSRF gate → configured Jellyfin link (SYNC-245, server API, relay)
//! → `.ts` reject → Jellyfin/Emby HLS shape → native fast path → yt-dlp
//! extract (T16) → generic direct-link content check ([`direct_link`]) →
//! ladder → paired HLS master → probe.
//!
//! Relay token minting is T20; native fast-path enrichment is N03
//! ([`enrich`], `YOUTUBE_CAPTION_ENRICH`).

pub mod audio_lang;
pub mod audio_tracks;
pub mod captions;
pub mod chapters;
pub mod check;
mod classify;
pub mod cors_probe;
mod direct_link;
pub mod enrich;
pub mod jellyfin;
pub mod ladder;
pub mod paired_hls;
pub mod stream_plan;
pub mod track_order;

use self::cors_probe::{CorsProbe, ProbeTransport, Verdict};
use self::ladder::{PLAYBACK_MAX_HEIGHT, build_selectable, ytdlp_selection_args};
use self::paired_hls::pick_paired_hls;
use self::stream_plan::plan;
use crate::config::JellyfinServer;
use crate::ytdlp::{VideoInfo, YtDlp};
use bakawatch_egress::guard::DnsLookup;
use bakawatch_egress::guard::{AllowList, assert_public_http_url_resolved_with_allowlist};
use bakawatch_schema::shared::PlaybackMode;

pub use crate::model::{
    AudioTrack, MediaStream, PairedAudio, PairedHls, PairedVideo, ResolveFailure, ResolvedMedia,
    SourceKind, TextTrack, TrackKind,
};

/// Re-exported so [`enrich`](self::enrich) and tests keep their paths.
pub(crate) use self::classify::{
    can_play_natively, has_direct_extension, is_native_provider, is_unsupported_mpeg_ts,
    shape_jellyfin_emby,
};

/// The Jellyfin branch (SYNC-245): `None` when `url` is not a configured
/// Jellyfin link. A configured-server URL that carries a key in an
/// unsupported shape is refused, so its key cannot reach `source_url` or the
/// yt-dlp path.
async fn resolve_jellyfin(
    url: &str,
    servers: &[JellyfinServer],
) -> Option<Result<ResolvedMedia, ResolveFailure>> {
    if let Some(link) = jellyfin::classify(url, servers) {
        tracing::debug!(branch = "jellyfin", kind = ?link.kind, "media resolve");
        return Some(jellyfin::resolve_link(&link).await);
    }
    jellyfin::carries_server_key(url, servers).then(|| {
        Err(ResolveFailure::MetadataFailed(
            jellyfin::UnsupportedLink.to_string(),
        ))
    })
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
        let span = tracing::info_span!("ytdlp.extract", media_host = %bakawatch_telemetry::redact::redact("mediaUrl", url));
        let _guard = span.enter();
        match Box::pin(self.fetch_video_info(url, format_args)).await {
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
    /// Configured Jellyfin servers (`[media] jellyfin`); empty disables the
    /// Jellyfin branch.
    pub jellyfin: &'a [JellyfinServer],
}

/// The native fast-path plan: the shaped URL plays directly, no extract.
fn native_media(input_url: &str, shaped: &str, title: String) -> ResolvedMedia {
    let stream = MediaStream {
        id: "default".to_owned(),
        src: shaped.to_owned(),
        height: None,
        label: "Default".to_owned(),
        codecs: None,
        adaptive: has_direct_extension(shaped) && shaped.contains(".m3u8"),
    };
    ResolvedMedia {
        source_url: input_url.to_owned(),
        playable_url: shaped.to_owned(),
        title,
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
        thumbnail_url: None,
        unavailable_text_tracks: Vec::new(),
        chapters: Vec::new(),
        sponsor_segments: Vec::new(),
    }
}

/// Run the pipeline (network only via injected dependencies).
pub async fn resolve_media_source<E: Extractor, T: ProbeTransport>(
    input: ResolveInput<'_, E, T>,
) -> Result<ResolvedMedia, ResolveFailure> {
    let checked = assert_public_http_url_resolved_with_allowlist(input.url, input.dns, input.allow)
        .map_err(|e| ResolveFailure::SsrfBlocked(e.to_string()))?;
    let checked_url = checked.to_string();

    // Configured Jellyfin links resolve through the server API, never the
    // raw-URL branches below. A configured-server URL that carries a key in
    // an unsupported shape is refused: its key must not reach `source_url`
    // or the yt-dlp path.
    if let Some(outcome) = resolve_jellyfin(&checked_url, input.jellyfin).await {
        return outcome;
    }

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
        tracing::debug!(branch = "native", media_host = %bakawatch_telemetry::redact::redact("url", input.url), "media resolve");
        return Ok(native_media(input.url, &shaped, title_fallback));
    }

    // The 1080 cap is enforced at extraction time: these selection args go
    // to the extractor, and the ladder below filters within the same bound.
    let format_args = ytdlp_selection_args(PLAYBACK_MAX_HEIGHT);
    let info = input
        .extractor
        .extract(&shaped, &format_args)
        .await
        .map_err(|e| ResolveFailure::MetadataFailed(e.0))?;

    // The generic extractor resolves anything it cannot parse as a "direct
    // video link". Verify that claim against what the server serves before the
    // URL becomes a playable stream: a text page is not media.
    if direct_link::is_generic_direct_link(&info, &shaped) {
        direct_link::verify_serves_media(input.cors, &shaped).await?;
    }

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

    let duration_secs = info.duration_secs.and_then(|d| u64::try_from(d).ok());
    Ok(ResolvedMedia {
        source_url: input.url.to_owned(),
        playable_url,
        title: if info.title.trim().is_empty() {
            title_fallback
        } else {
            info.title.clone()
        },
        duration_secs,
        author: info.author.clone(),
        playback_mode,
        source_kind: SourceKind::Extracted,
        streams,
        default_stream_id,
        text_tracks: captions::build_text_tracks(&info.subtitles, info.language.as_deref()),
        audio_tracks: audio_tracks::build_audio_tracks(&info.formats, info.language.as_deref()),
        is_live: info.is_live,
        paired_hls: paired,
        thumbnail_url: None,
        unavailable_text_tracks: Vec::new(),
        chapters: chapters::build_chapters(&info.chapters, duration_secs),
        sponsor_segments: Vec::new(),
    })
}

#[cfg(test)]
mod tests;
