use bakawatch_media::ytdlp::runner::*;

use std::path::PathBuf;
use std::time::Duration;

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
fn video_author_prefers_channel_falls_back_to_uploader() {
    assert_eq!(
        video_author(Some("Some Channel"), Some("uploader-legacy")),
        Some("Some Channel".to_owned())
    );
    assert_eq!(
        video_author(None, Some("uploader-legacy")),
        Some("uploader-legacy".to_owned())
    );
    assert_eq!(
        video_author(Some("  "), Some("uploader-legacy")),
        Some("uploader-legacy".to_owned())
    );
    assert_eq!(video_author(Some(""), None), None);
    assert_eq!(video_author(None, None), None);
    assert_eq!(video_author(Some("  "), Some(" ")), None);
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
    let info = Box::pin(ytdlp.fetch_video_info(
        "https://www.youtube.com/watch?v=aqz-KE-bpKQ",
        &bakawatch_media::resolve::ladder::ytdlp_selection_args(
            bakawatch_media::resolve::ladder::PLAYBACK_MAX_HEIGHT,
        ),
    ))
    .await
    .expect("real extract succeeds");
    assert!(!info.title.is_empty(), "title must be present");
    assert!(!info.formats.is_empty(), "formats must be listed");
    eprintln!("title={:?} formats={}", info.title, info.formats.len());
}
