use bakawatch_media::ytdlp::metrics::*;
use bakawatch_schema::http::system::YtDlpMetrics;

use yt_dlp::events::{DownloadEvent, EventHook};

fn fetched_event() -> DownloadEvent {
    DownloadEvent::VideoFetchFailed {
        url: "https://example.com/v".to_owned(),
        error: "boom".to_owned(),
        duration: std::time::Duration::from_secs(1),
    }
}

#[tokio::test]
async fn hook_counts_matching_events() {
    let hook = MetricsHook::new();
    hook.on_event(&fetched_event())
        .await
        .expect("hook is infallible");
    hook.on_event(&fetched_event())
        .await
        .expect("hook is infallible");
    hook.on_event(&DownloadEvent::PostProcessFailed {
        input_path: "/tmp/x".into(),
        operation: yt_dlp::events::PostProcessOperation::EmbedThumbnail {
            thumbnail_path: "/tmp/t".into(),
        },
        error: "e".to_owned(),
    })
    .await
    .expect("hook is infallible");

    let m = hook.metrics();
    assert_eq!(m.video_fetch_failed, 2);
    assert_eq!(m.postprocess_failed, 1);
    assert_eq!(m.video_fetched, 0);
}

#[tokio::test]
async fn hook_ignores_unrelated_events() {
    let hook = MetricsHook::new();
    hook.on_event(&DownloadEvent::DownloadProgress {
        download_id: 1,
        downloaded_bytes: 10,
        total_bytes: 100,
        speed_bytes_per_sec: 1.0,
        eta_seconds: None,
    })
    .await
    .expect("hook is infallible");
    assert_eq!(hook.metrics(), YtDlpMetrics::default());
}
