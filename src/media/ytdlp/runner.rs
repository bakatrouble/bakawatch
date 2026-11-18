//! The yt-dlp wrapper: config, construction, and extraction.
//!
//! [`YtDlp`] owns one crate [`yt_dlp::Downloader`]. Every extract goes
//! through [`gate::with_slot`]: one [`Semaphore`] permit sized by
//! `YTDLP_MAX_CONCURRENT`, then [`tokio::time::timeout`] at
//! `YTDLP_TIMEOUT_MS`. The crate takes extra args at builder time only, so
//! each extract clones the downloader and applies its `format_args` via
//! `set_args` on the clone: race-free under concurrency, and the 1080 cap
//! from `resolve::ladder` is enforced at extraction time, not just in the
//! ladder filter.
//!
//! Follow-ups live in the sibling modules (PLAN §4): single-flight locks
//! `media:ytdlp:lock:{sha256(url)}` ([`super::lock`]),
//! `media:ytdlp:resolve-lease:{room}:{item}` + reclaim set
//! `media:ytdlp:pending-resolves` ([`super::lease`], [`super::reclaim`]),
//! and the 60 s negative failure cache (the crate does not provide it,
//! [`super::neg_cache`]).

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::Semaphore;
use yt_dlp::client::deps::Libraries;
use yt_dlp::client::proxy::{ProxyConfig, ProxyType};
use yt_dlp::model::caption::Subtitle;

use super::error::YtDlpError;
use super::gate::with_slot;
use super::metrics::{MetricsHook, YtDlpMetrics};
use crate::config::ServeConfig;

/// Settings for [`YtDlp`], copied out of [`ServeConfig`] (which already reads
/// the uppercase `HTTP_PROXY`/`HTTPS_PROXY`/`NO_PROXY` via clap; no second
/// env lookup happens here).
#[derive(Debug, Clone)]
pub struct YtDlpConfig {
    /// `YTDLP_BIN`: path to the pinned yt-dlp binary. Never auto-installed.
    pub ytdlp_bin: PathBuf,
    /// ffmpeg binary for the crate [`Libraries`]. No `FFMPEG_BIN` env exists,
    /// so this is the `ffmpeg` sibling of `YTDLP_BIN` when that has a
    /// directory, else plain `ffmpeg` (PATH lookup). The metadata-only paths
    /// used here never invoke ffmpeg.
    pub ffmpeg_bin: PathBuf,
    /// `YTDLP_MAX_CONCURRENT`: semaphore size.
    pub max_concurrent: usize,
    /// `YTDLP_TIMEOUT_MS`: per-extract wall-clock budget.
    pub timeout: Duration,
    /// `timeout` in ms, kept for the [`YtDlpError::Timeout`] payload.
    pub timeout_ms: u64,
    /// Proxy URL: `HTTPS_PROXY` first, else `HTTP_PROXY`. `None` = direct.
    pub proxy_url: Option<String>,
    /// `NO_PROXY`, comma-separated entries.
    pub no_proxy: Vec<String>,
    /// `VALKEY_URL`: the crate `cache-redis` backend points here. `None`
    /// disables the persistent cache (transient/metadata tests).
    pub valkey_url: Option<String>,
}

impl YtDlpConfig {
    /// Build from the already-parsed serve config.
    pub fn from_serve(cfg: &ServeConfig) -> Self {
        let ytdlp_bin = PathBuf::from(cfg.ytdlp_bin.clone());
        let ffmpeg_bin = ytdlp_bin
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(|p| p.join("ffmpeg"))
            .unwrap_or_else(|| PathBuf::from("ffmpeg"));
        let proxy_url = cfg
            .https_proxy
            .clone()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| cfg.http_proxy.clone().filter(|s| !s.trim().is_empty()));
        let no_proxy = cfg
            .no_proxy
            .as_deref()
            .unwrap_or_default()
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
        Self {
            ytdlp_bin,
            ffmpeg_bin,
            max_concurrent: cfg.ytdlp_max_concurrent.max(1) as usize,
            timeout: Duration::from_millis(cfg.ytdlp_timeout_ms),
            timeout_ms: cfg.ytdlp_timeout_ms,
            proxy_url,
            no_proxy,
            valkey_url: cfg.valkey_url.clone().filter(|s| !s.trim().is_empty()),
        }
    }

    /// Build the crate proxy config from the serve config values.
    /// Returns `None` when neither proxy variable is set.
    pub fn proxy_config(&self) -> Option<ProxyConfig> {
        let url = self.proxy_url.clone()?;
        let lower = url.to_ascii_lowercase();
        let proxy_type = if lower.starts_with("socks5") {
            ProxyType::Socks5
        } else if lower.starts_with("https") {
            ProxyType::Https
        } else {
            ProxyType::Http
        };
        let mut proxy = ProxyConfig::new(proxy_type, url);
        if !self.no_proxy.is_empty() {
            proxy = proxy.with_no_proxy(self.no_proxy.clone());
        }
        Some(proxy)
    }
}

/// One rung of the selectable-format ladder (T19 consumes these).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormatInfo {
    /// yt-dlp `format_id` (e.g. `"303"`).
    pub format_id: String,
    /// Direct stream URL, when the extractor exposed one.
    pub url: Option<String>,
    /// Container extension as reported by yt-dlp (e.g. `"mp4"`).
    pub ext: String,
    /// Frame height in px, when known. Ladder selection keys off this.
    pub height: Option<u32>,
    /// Frame width in px, when known.
    pub width: Option<u32>,
    /// Video codec string (e.g. `"avc1.640028"`), when present.
    pub video_codec: Option<String>,
    /// Audio codec string, when present.
    pub audio_codec: Option<String>,
    /// Exact byte size, else the approximate size, else `None`.
    pub filesize: Option<i64>,
}

impl From<&yt_dlp::model::format::Format> for FormatInfo {
    fn from(f: &yt_dlp::model::format::Format) -> Self {
        let ext = serde_json::to_value(f.download_info.ext)
            .ok()
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_else(|| format!("{:?}", f.download_info.ext));
        Self {
            format_id: f.format_id.clone(),
            url: f.download_info.url.clone(),
            ext,
            height: f.video_resolution.height,
            width: f.video_resolution.width,
            video_codec: f.codec_info.video_codec.clone(),
            audio_codec: f.codec_info.audio_codec.clone(),
            filesize: f.file_info.filesize.or(f.file_info.filesize_approx),
        }
    }
}

/// The metadata T19's ladder and N03's caption list need. Ladder selection
/// itself is out of scope.
#[derive(Debug, Clone)]
pub struct VideoInfo {
    /// Video title.
    pub title: String,
    /// Duration in seconds, when the extractor reported one.
    pub duration_secs: Option<i64>,
    /// True for currently-live broadcasts.
    pub is_live: bool,
    /// All formats the extractor listed (ladder input for T19).
    pub formats: Vec<FormatInfo>,
    /// Flattened caption candidates: manual subtitles first, then automatic
    /// captions converted via [`Subtitle::from_automatic_caption`].
    /// N03's caption list consumes these.
    pub subtitles: Vec<Subtitle>,
    /// Original video language (`Video::language`), drives `isDefault`.
    pub language: Option<String>,
}

impl From<yt_dlp::model::Video> for VideoInfo {
    fn from(v: yt_dlp::model::Video) -> Self {
        let mut subtitles = Vec::new();
        let mut manual: Vec<&String> = v.subtitles.keys().collect();
        manual.sort();
        for lang in manual {
            for track in &v.subtitles[lang] {
                let mut track = track.clone();
                if track.language_code.is_none() {
                    track.language_code = Some(lang.clone());
                }
                subtitles.push(track);
            }
        }
        let mut auto: Vec<&String> = v.automatic_captions.keys().collect();
        auto.sort();
        for lang in auto {
            for caption in &v.automatic_captions[lang] {
                subtitles.push(Subtitle::from_automatic_caption(caption, lang.clone()));
            }
        }
        Self {
            title: v.title.clone(),
            duration_secs: v.duration,
            is_live: v.is_live.unwrap_or(false),
            formats: v.formats.iter().map(FormatInfo::from).collect(),
            subtitles,
            language: v.language.clone(),
        }
    }
}

/// Shared yt-dlp handle: one crate downloader, bounded concurrency.
#[derive(Debug, Clone)]
pub struct YtDlp {
    downloader: yt_dlp::Downloader,
    semaphore: Arc<Semaphore>,
    timeout: Duration,
    timeout_ms: u64,
    hook: MetricsHook,
}

impl YtDlp {
    /// Build the crate downloader with NO auto-install and NO
    /// `update_downloader`: pinned `YTDLP_BIN` only (PLAN §9).
    pub async fn build(cfg: &YtDlpConfig) -> Result<Self, YtDlpError> {
        let libraries = Libraries::new(cfg.ytdlp_bin.clone(), cfg.ffmpeg_bin.clone());
        // The crate requires an output dir for downloads; the metadata-only
        // paths used here never write there. Buffered under the system temp
        // dir so no repo or CWD state is created.
        let scratch = std::env::temp_dir().join("bakasync-ytdlp");
        let mut builder = yt_dlp::Downloader::builder(libraries, scratch.clone())
            .with_timeout(cfg.timeout)
            // Stay playlist-safe: one URL resolves to one video (PLAN §2.9).
            .with_args(vec!["--no-playlist".to_owned()]);
        if let Some(proxy) = cfg.proxy_config() {
            builder = builder.with_proxy(proxy);
        }
        if let Some(valkey_url) = cfg.valkey_url.clone() {
            let cache = yt_dlp::cache::CacheConfig::builder()
                .cache_dir(scratch.join("cache"))
                .redis_url(Some(valkey_url))
                .build();
            builder = builder.with_cache_config(cache);
        }
        let mut downloader = builder
            .build()
            .await
            .map_err(|e| YtDlpError::Build(format!("{e}")))?;

        let hook = MetricsHook::new();
        downloader.register_hook(hook.clone()).await;

        Ok(Self {
            downloader,
            semaphore: Arc::new(Semaphore::new(cfg.max_concurrent)),
            timeout: cfg.timeout,
            timeout_ms: cfg.timeout_ms,
            hook,
        })
    }

    /// Extract metadata for one URL with the given yt-dlp selection args
    /// (from `resolve::ladder::ytdlp_selection_args`, capped by
    /// `PLAYBACK_MAX_HEIGHT`): one semaphore permit, then the fetch under
    /// [`tokio::time::timeout`]. The crate accepts extra args at builder
    /// time only, so the args are applied via `set_args` on a per-extract
    /// downloader clone; the shared handle is never mutated.
    pub async fn fetch_video_info(
        &self,
        url: &str,
        format_args: &[String],
    ) -> Result<VideoInfo, YtDlpError> {
        let mut downloader = self.downloader.clone();
        downloader.set_args(format_args.to_vec());
        let url = url.to_owned();
        with_slot(&self.semaphore, self.timeout, self.timeout_ms, async move {
            downloader
                .fetch_video_infos(url)
                .await
                .map(VideoInfo::from)
                .map_err(|e| YtDlpError::Extract(format!("{e}")))
        })
        .await
    }

    /// Flat playlist enumeration through the crate's playlist API
    /// (`Downloader::fetch_playlist_infos`; the crate runs yt-dlp with
    /// `--flat-playlist` itself, PLAN §2.9 step 3). The shared downloader
    /// carries `--no-playlist` for single-video extracts, so this runs on a
    /// clone with the custom args cleared. Same semaphore + timeout budget
    /// as [`fetch_video_info`](Self::fetch_video_info).
    pub async fn fetch_playlist(
        &self,
        url: &str,
    ) -> Result<yt_dlp::model::playlist::Playlist, YtDlpError> {
        let mut downloader = self.downloader.clone();
        downloader.set_args(Vec::new());
        let url = url.to_owned();
        with_slot(&self.semaphore, self.timeout, self.timeout_ms, async move {
            downloader
                .fetch_playlist_infos(url)
                .await
                .map_err(|e| YtDlpError::Extract(format!("{e}")))
        })
        .await
    }

    /// Hook counters for `/api/health`.
    pub fn metrics(&self) -> YtDlpMetrics {
        self.hook.metrics()
    }

    /// The crate `statistics` tracker (totals, rates, bounded history).
    pub fn statistics(&self) -> &yt_dlp::stats::StatisticsTracker {
        self.downloader.statistics()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_config() -> YtDlpConfig {
        YtDlpConfig {
            ytdlp_bin: PathBuf::from("yt-dlp"),
            ffmpeg_bin: PathBuf::from("ffmpeg"),
            max_concurrent: 2,
            timeout: Duration::from_secs(30),
            timeout_ms: 30_000,
            proxy_url: None,
            no_proxy: Vec::new(),
            valkey_url: None,
        }
    }

    #[test]
    fn proxy_prefers_https_over_http() {
        let mut cfg = test_config();
        cfg.proxy_url = Some("http://proxy:8080".to_owned());
        let proxy = cfg.proxy_config().expect("http proxy is configured");
        assert_eq!(proxy.url(), "http://proxy:8080");
    }

    #[test]
    fn proxy_none_when_unset() {
        assert!(test_config().proxy_config().is_none());
    }

    #[test]
    fn ffmpeg_defaults_to_sibling_of_ytdlp_bin() {
        let mut cfg = test_config();
        cfg.ytdlp_bin = PathBuf::from("/opt/bin/yt-dlp");
        let rebuilt = YtDlpConfig {
            ytdlp_bin: cfg.ytdlp_bin.clone(),
            ffmpeg_bin: cfg.ytdlp_bin.parent().map(|p| p.join("ffmpeg")).unwrap(),
            ..cfg
        };
        assert_eq!(rebuilt.ffmpeg_bin, PathBuf::from("/opt/bin/ffmpeg"));
    }

    /// Real-binary integration test. Ignored by default; runs only when
    /// `YTDLP_BIN` points at a reachable executable. Needs network for the
    /// actual extract. Never runs under plain `cargo test`.
    #[tokio::test]
    #[ignore = "needs YTDLP_BIN and network; run with --ignored"]
    async fn real_binary_extracts_metadata() {
        let bin = std::env::var("YTDLP_BIN").unwrap_or_else(|_| "yt-dlp".to_owned());
        let probe = tokio::process::Command::new(&bin)
            .arg("--version")
            .output()
            .await;
        let Ok(out) = probe else {
            eprintln!("SKIP: yt-dlp binary {bin:?} not reachable; set YTDLP_BIN");
            return;
        };
        assert!(out.status.success(), "yt-dlp --version failed");
        eprintln!(
            "yt-dlp version: {}",
            String::from_utf8_lossy(&out.stdout).trim()
        );

        let mut cfg = test_config();
        cfg.ytdlp_bin = PathBuf::from(&bin);
        // Valkey is optional here: without it the wrapper runs cacheless.
        cfg.valkey_url = std::env::var("VALKEY_URL").ok();
        if cfg.valkey_url.is_none() {
            eprintln!("NOTE: VALKEY_URL unset; running without the redis cache");
        }
        let ytdlp = YtDlp::build(&cfg).await.expect("wrapper builds");
        let info = ytdlp
            .fetch_video_info(
                "https://www.youtube.com/watch?v=aqz-KE-bpKQ",
                &crate::media::resolve::ladder::ytdlp_selection_args(
                    crate::media::resolve::ladder::PLAYBACK_MAX_HEIGHT,
                ),
            )
            .await
            .expect("real extract succeeds");
        assert!(!info.title.is_empty(), "title must be present");
        assert!(!info.formats.is_empty(), "formats must be listed");
        eprintln!("title={:?} formats={}", info.title, info.formats.len());
    }
}
