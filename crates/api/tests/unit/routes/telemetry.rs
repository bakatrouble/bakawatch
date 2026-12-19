use axum::http::StatusCode;
use bakawatch_api::routes::transport::telemetry::*;
use bakawatch_telemetry::config::TelemetryArgs;
use tower::ServiceExt as _;

async fn answer(args: TelemetryArgs) -> serde_json::Value {
    let response = router(args)
        .oneshot(
            axum::http::Request::builder()
                .uri("/telemetry")
                .body(axum::body::Body::empty())
                .expect("request builds"),
        )
        .await
        .expect("route responds");
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body");
    serde_json::from_slice(&bytes).expect("json body")
}

#[tokio::test]
async fn off_without_a_browser_dsn() {
    let body = answer(TelemetryArgs {
        // The backend DSN never reaches the page.
        sentry_dsn: Some("https://k@sentry.example/1".to_owned()),
        ..TelemetryArgs::default()
    })
    .await;
    assert!(body["dsn"].is_null());
    assert!(body["tunnel"].is_null());
    assert_eq!(body["environment"], "production");
}

#[tokio::test]
async fn reports_the_browser_project_and_sampling() {
    let body = answer(TelemetryArgs {
        browser_sentry_dsn: Some("  https://k@sentry.example/2  ".to_owned()),
        environment: "staging".to_owned(),
        traces_sample_rate: 2.0,
        replays_session_sample_rate: -1.0,
        replays_on_error_sample_rate: 0.5,
        ..TelemetryArgs::default()
    })
    .await;
    assert_eq!(body["dsn"], "https://k@sentry.example/2");
    assert_eq!(body["environment"], "staging");
    assert_eq!(body["tunnel"], "/api/otlp/v1/traces");
    // Out-of-range sampling is clamped for the page too.
    assert_eq!(body["tracesSampleRate"], 1.0);
    assert_eq!(body["replaysSessionSampleRate"], 0.0);
    assert_eq!(body["replaysOnErrorSampleRate"], 0.5);
}
