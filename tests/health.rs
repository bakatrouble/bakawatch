#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::dbg_macro,
    clippy::todo,
    clippy::unimplemented,
    reason = "test code: panics and dbg output are the failure report"
)]
// Test-only crate: tests fail loudly on bugs instead of threading typed
// errors everywhere (see `Cargo.toml [lints]`).

use axum::body::Body;
use axum::http::{Request, StatusCode};
use serde_json::{Value, json};
use tower::ServiceExt;

use bakawatch_api::routes::transport::health::HealthState;
use bakawatch_api::routes::transport::health::router;
use bakawatch_media::ytdlp::{YtDlp, YtDlpConfig};
use bakawatch_ratelimit::metrics::RateLimitMetrics;
use bakawatch_schema::http::system::YtDlpMetrics;

fn fake_metrics() -> YtDlpMetrics {
    YtDlpMetrics {
        video_fetched: 7,
        video_fetch_failed: 1,
        formats_selected: 5,
        postprocess_started: 2,
        postprocess_completed: 1,
        postprocess_failed: 1,
    }
}

/// Crate-shaped `GlobalSnapshot` JSON (`Duration` is `{secs, nanos}`,
/// keys are the crate's snake_case names).
fn fake_stats() -> Value {
    json!({
        "downloads": {"attempted": 3, "completed": 2, "total_duration": {"secs": 9, "nanos": 0}},
        "fetches": {"attempted": 8, "succeeded": 7},
        "post_processing": {"attempted": 0},
        "playlists": {"playlists_fetched": 1},
        "active_count": 0,
        "active_downloads": [],
        "recent_downloads": [],
    })
}

fn state_up() -> HealthState {
    HealthState::fake(true, false, fake_metrics(), Some(fake_stats()))
}

async fn get(app: axum::Router, uri: &str) -> (StatusCode, Value) {
    let response = app
        .oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let body = axum::body::to_bytes(response.into_body(), 64 * 1024)
        .await
        .unwrap();
    (status, serde_json::from_slice(&body).unwrap())
}

#[tokio::test]
async fn health_body_shape_with_fake_metrics_and_fake_ping() {
    let (status, value) = get(
        axum::Router::new().nest("/api", router(state_up())),
        "/api/health",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(value["ok"], json!(true));
    assert_eq!(value["valkey"], json!("up"));
    assert_eq!(value["draining"], json!(false));
    assert_eq!(
        value["ytDlp"]["metrics"],
        json!({
            "videoFetched": 7,
            "videoFetchFailed": 1,
            "formatsSelected": 5,
            "postprocessStarted": 2,
            "postprocessCompleted": 1,
            "postprocessFailed": 1,
        })
    );
    assert_eq!(value["ytDlp"]["statistics"], fake_stats());
}

#[tokio::test]
async fn health_reports_zeroed_rate_limits_by_default() {
    let (_, value) = get(
        axum::Router::new().nest("/api", router(state_up())),
        "/api/health",
    )
    .await;
    assert_eq!(
        value["rateLimit"],
        json!({
            "limits": {
                "proxy_ip": { "rejected": 0 },
                "proxy_token": { "rejected": 0 },
                "media_check": { "rejected": 0 },
                "playlist_preview": { "rejected": 0 },
            },
        })
    );
}

#[tokio::test]
async fn health_reports_shared_rate_limit_rejections() {
    let metrics = RateLimitMetrics::new();
    metrics.record_rejected("media_check");
    metrics.record_rejected("media_check");
    metrics.record_rejected("proxy_ip");
    let state = state_up().with_rate_metrics(metrics);
    let (status, value) = get(
        axum::Router::new().nest("/api", router(state)),
        "/api/health",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(value["rateLimit"]["limits"]["media_check"]["rejected"], 2);
    assert_eq!(value["rateLimit"]["limits"]["proxy_ip"]["rejected"], 1);
    assert_eq!(value["rateLimit"]["limits"]["proxy_token"]["rejected"], 0);
}

#[tokio::test]
async fn live_ytdlp_handle_reports_the_crate_statistics_json() {
    // Needs a yt-dlp binary; skip (do not fail) where none is installed.
    let cfg = YtDlpConfig {
        ytdlp_bin: std::path::PathBuf::from("yt-dlp"),
        ffmpeg_bin: std::path::PathBuf::from("ffmpeg"),
        max_concurrent: 1,
        timeout: std::time::Duration::from_secs(30),
        timeout_ms: 30_000,
        proxy_url: None,
        no_proxy: Vec::new(),
        valkey_url: None,
    };
    let ytdlp = match YtDlp::build(&cfg).await {
        Ok(handle) => handle,
        Err(err) => {
            eprintln!("SKIP: yt-dlp unavailable ({err})");
            return;
        }
    };
    let store = bakawatch_store::test_helpers::live_store().await;
    let hub = bakawatch_realtime::hub::RoomHub::new(store.clone());
    let state = HealthState::live(&store, &hub, Some(&ytdlp));
    let (_, value) = get(
        axum::Router::new().nest("/api", router(state)),
        "/api/health",
    )
    .await;
    let statistics = &value["ytDlp"]["statistics"];
    assert!(
        statistics.is_object(),
        "live handle must report a statistics object, got: {statistics}"
    );
    assert_eq!(statistics["active_count"], json!(0));
    assert!(
        statistics["downloads"].is_object() && statistics["playlists"].is_object(),
        "statistics must carry the crate's sections, got: {statistics}"
    );
}

#[tokio::test]
async fn health_reports_503_when_valkey_down() {
    let state = HealthState::fake(false, false, YtDlpMetrics::default(), None);
    let (status, value) = get(
        axum::Router::new().nest("/api", router(state)),
        "/api/health",
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(value["ok"], json!(false));
    assert_eq!(value["valkey"], json!("down"));
}

#[tokio::test]
async fn ready_reports_503_while_draining() {
    let state = HealthState::fake(true, true, YtDlpMetrics::default(), None);
    let (status, value) = get(
        axum::Router::new().nest("/api", router(state)),
        "/api/ready",
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(value["ok"], json!(false));
    assert_eq!(value["ready"], json!(false));
    assert_eq!(value["draining"], json!(true));
    assert_eq!(value["valkey"], json!("up"));
}

#[tokio::test]
async fn ready_reports_503_when_valkey_down() {
    let state = HealthState::fake(false, false, YtDlpMetrics::default(), None);
    let (status, value) = get(
        axum::Router::new().nest("/api", router(state)),
        "/api/ready",
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(value["ready"], json!(false));
    assert_eq!(value["valkey"], json!("down"));
}

#[tokio::test]
async fn ready_reports_200_when_all_good() {
    let (status, value) = get(
        axum::Router::new().nest("/api", router(state_up())),
        "/api/ready",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        value,
        json!({ "ok": true, "ready": true, "draining": false, "valkey": "up" })
    );
}

#[tokio::test]
async fn live_valkey_probes_are_200() {
    let store = bakawatch_store::test_helpers::live_store().await;
    let hub = bakawatch_realtime::hub::RoomHub::new(store.clone());
    let state = HealthState::live(&store, &hub, None);
    let (health_status, health) = get(
        axum::Router::new().nest("/api", router(state.clone())),
        "/api/health",
    )
    .await;
    assert_eq!(health_status, StatusCode::OK);
    assert_eq!(health["ok"], json!(true));
    assert_eq!(health["valkey"], json!("up"));
    assert_eq!(health["ytDlp"]["statistics"], Value::Null);
    let (ready_status, ready) = get(
        axum::Router::new().nest("/api", router(state)),
        "/api/ready",
    )
    .await;
    assert_eq!(ready_status, StatusCode::OK);
    assert_eq!(ready["ready"], json!(true));
}
