//! Remote media resolve pipeline.
//!
//! Order: SSRF gate → configured Jellyfin link (server API, relay)
//! → `.ts` reject → Jellyfin/Emby HLS shape → native fast path → yt-dlp
//! extract → generic direct-link content check ([`direct_link`]) →
//! ladder → paired HLS master → probe.
//!
//! Relay token minting is done by the media proxy. YouTube caption tracks come from the yt-dlp
//! extract (`captions::build_text_tracks`), which native providers always take.

pub mod audio_lang;
pub mod audio_tracks;
pub mod captions;
pub mod chapters;
pub mod check;
mod classify;
pub mod cors_probe;
pub mod direct_link;
pub mod jellyfin;
pub mod ladder;
pub mod paired_hls;
pub mod stream_plan;
pub mod track_order;

use self::cors_probe::{CorsProbe, ProbeTransport, Verdict};
use self::ladder::{PLAYBACK_MAX_HEIGHT, Selectable, build_selectable, ytdlp_selection_args};
use self::paired_hls::pick_paired_hls;
use self::stream_plan::plan;
use crate::config::JellyfinServer;
use crate::ytdlp::{VideoInfo, YtDlp};
use bakawatch_egress::guard::DnsLookup;
use bakawatch_egress::guard::{AllowList, assert_public_http_url_resolved_with_allowlist};
use bakawatch_schema::shared::PlaybackMode;

pub use crate::model::{PairedAudio, PairedHls, PairedVideo, ResolveFailure, ResolvedMedia};
use bakawatch_schema::room::{MediaStream, SourceKind};

/// The test binary is a separate crate, so the shape helper needs `pub`.
pub use self::classify::shape_jellyfin_emby;
/// Re-exported so [`enrich`](self::enrich) and tests keep their paths.
pub(crate) use self::classify::{
    can_play_natively, has_direct_extension, is_native_provider, is_unsupported_mpeg_ts,
};

/// The Jellyfin branch: `None` when `url` is not a configured
/// Jellyfin link. A configured-server URL that carries a key in an
/// unsupported shape is refused, so its key cannot reach `source_url` or the
/// yt-dlp path.
async fn resolve_jellyfin(
    url: &str,
    servers: &[JellyfinServer],
) -> Option<Result<ResolvedMedia, ResolveFailure>> {
    if let Some(link) = jellyfin::classify(url, servers) {
        tracing::debug!(branch = "jellyfin", kind = ?link.kind, "media resolve");
        return Some(link.resolve_link().await);
    }
    jellyfin::carries_server_key(url, servers).then(|| {
        Err(ResolveFailure::MetadataFailed(
            jellyfin::UnsupportedLink.to_string(),
        ))
    })
}

/// Metadata fetch for one URL. `YtDlp` implements this; tests use a fake so
/// they never touch the network. The per-extract `format_args` come from
/// [`ytdlp_selection_args`] (capped by [`PLAYBACK_MAX_HEIGHT`]); yt-dlp applies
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

/// Log a failed extract.
fn log_extract_failed() {
    tracing::debug!(outcome = "failed", "ytdlp extract");
}

impl Extractor for YtDlp {
    async fn extract(
        &self,
        url: &str,
        format_args: &[String],
    ) -> Result<VideoInfo, ExtractFailure> {
        let span = tracing::info_span!("ytdlp.extract", media_host = %bakawatch_telemetry::redact::redact("mediaUrl", url));
        let _guard = span.enter();
        let outcome = Box::pin(self.fetch_video_info(url, format_args))
            .await
            .map_err(|e| ExtractFailure(e.to_string()));
        if let Ok(info) = &outcome {
            info.log_extract_ok();
        } else {
            log_extract_failed();
        }
        outcome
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
    /// yt-dlp extractor or a test fake.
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

/// Extraction stage output: the metadata plus the streams picked from it.
struct Extraction {
    info: VideoInfo,
    selected: Selectable,
    paired: Option<PairedHls>,
}

/// The playable stream chosen for the response.
struct Playback {
    url: String,
    streams: Vec<MediaStream>,
    default_stream_id: Option<String>,
    mode: PlaybackMode,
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
    if let Some(media) = input.native_fast_path(&shaped, title_fallback.clone()) {
        return Ok(media);
    }

    let Extraction {
        info,
        selected,
        paired,
    } = input.extract_streams(&shaped).await?;
    let playback = input.choose_playback(selected, paired.as_ref()).await?;
    Ok(info.assembled_media(playback, paired, input.url, title_fallback))
}

impl<E: Extractor, T: ProbeTransport> ResolveInput<'_, E, T> {
    /// The native fast path, when the shaped URL plays directly.
    fn native_fast_path(&self, shaped: &str, title: String) -> Option<ResolvedMedia> {
        // Native providers (YouTube, Vimeo) always resolve through yt-dlp; the
        // room's YouTube iframe option decides playback, not the resolver.
        if !can_play_natively(shaped) || is_native_provider(shaped) {
            return None;
        }
        tracing::debug!(branch = "native", media_host = %bakawatch_telemetry::redact::redact("url", self.url), "media resolve");
        Some(native_media(self.url, shaped, title))
    }
}

impl<E: Extractor, T: ProbeTransport> ResolveInput<'_, E, T> {
    /// Extract metadata for `shaped` and pick its stream choices.
    async fn extract_streams(&self, shaped: &str) -> Result<Extraction, ResolveFailure> {
        // The 1080 cap is enforced at extraction time: these selection args go
        // to the extractor, and the ladder below filters within the same bound.
        let format_args = ytdlp_selection_args(PLAYBACK_MAX_HEIGHT);
        let info = self
            .extractor
            .extract(shaped, &format_args)
            .await
            .map_err(|e| ResolveFailure::MetadataFailed(e.0))?;

        // The generic extractor resolves anything it cannot parse as a "direct
        // video link". Verify that claim against what the server serves before the
        // URL becomes a playable stream: a text page is not media.
        if info.is_generic_direct_link(shaped) {
            self.cors.verify_serves_media(shaped).await?;
        }

        let selected = build_selectable(&info.formats, shaped, PLAYBACK_MAX_HEIGHT);
        let paired = pick_paired_hls(&info.formats, PLAYBACK_MAX_HEIGHT, info.language.as_deref());
        if selected.streams.is_empty() && paired.is_none() {
            return Err(ResolveFailure::MetadataFailed(
                "no playable streams were found for this URL".to_owned(),
            ));
        }
        Ok(Extraction {
            info,
            selected,
            paired,
        })
    }
}

impl<T: ProbeTransport> CorsProbe<T> {
    /// Whether the browser may fetch the playable URL directly. Paired masters
    /// are relay-only (server fetches the child playlists), so the browser-side
    /// CORS probe does not apply.
    async fn browser_can_fetch(
        &self,
        paired: bool,
        playable_url: &str,
    ) -> Result<bool, ResolveFailure> {
        if paired {
            return Ok(false);
        }
        match self.probe(playable_url).await {
            Verdict::Allowed => Ok(true),
            Verdict::Blocked => Ok(false),
            Verdict::Unreachable => Err(ResolveFailure::SourceUnreachable(
                "the media host refused or could not serve this URL".to_owned(),
            )),
        }
    }
}

impl<E: Extractor, T: ProbeTransport> ResolveInput<'_, E, T> {
    /// Pick the playable stream and its playback mode.
    async fn choose_playback(
        &self,
        selected: Selectable,
        paired: Option<&PairedHls>,
    ) -> Result<Playback, ResolveFailure> {
        // Split-AV (YouTube-style separate video/audio HLS): the paired master
        // is the playable stream, not the ladder leftover.
        let (url, streams, default_stream_id) = if let Some(paired) = paired {
            selected.apply_paired_master(paired)
        } else {
            let Selectable {
                playable_url,
                streams,
                default_id,
            } = selected;
            (playable_url, streams, default_id)
        };
        let cors_allowed = self.cors.browser_can_fetch(paired.is_some(), &url).await?;
        let mode = match paired {
            Some(_) => PlaybackMode::Relay,
            None => plan(&url, self.url, false, cors_allowed),
        };
        Ok(Playback {
            url,
            streams,
            default_stream_id,
            mode,
        })
    }
}

impl VideoInfo {
    /// Log a successful extract with its format count.
    fn log_extract_ok(&self) {
        tracing::debug!(
            outcome = "ok",
            formats = self.formats.len(),
            "ytdlp extract"
        );
    }
}

impl VideoInfo {
    /// Assemble the extracted response from its metadata and chosen playback.
    fn assembled_media(
        &self,
        playback: Playback,
        paired: Option<PairedHls>,
        source_url: &str,
        title_fallback: String,
    ) -> ResolvedMedia {
        let duration_secs = self.duration_secs.and_then(|d| u64::try_from(d).ok());
        let title = if self.title.trim().is_empty() {
            title_fallback
        } else {
            self.title.clone()
        };
        ResolvedMedia {
            source_url: source_url.to_owned(),
            playable_url: playback.url,
            title,
            duration_secs,
            author: self.author.clone(),
            playback_mode: playback.mode,
            source_kind: SourceKind::Extracted,
            streams: playback.streams,
            default_stream_id: playback.default_stream_id,
            text_tracks: captions::build_text_tracks(&self.subtitles, self.language.as_deref()),
            audio_tracks: audio_tracks::build_audio_tracks(&self.formats, self.language.as_deref()),
            is_live: self.is_live,
            paired_hls: paired,
            thumbnail_url: None,
            unavailable_text_tracks: Vec::new(),
            chapters: chapters::build_chapters(&self.chapters, duration_secs),
            sponsor_segments: Vec::new(),
        }
    }
}
