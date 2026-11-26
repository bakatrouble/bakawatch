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

//! SYNC-295: every error answer of the assembled router is an RFC 9457
//! problem, including the answers of the merged OTLP proxy and SPA.
//!
//! The router is `bakawatch::app::build_app`, the same assembly the binary
//! serves, on a live Valkey keyspace (`VALKEY_TEST_URL`).

use std::net::SocketAddr;

use clap::Parser as _;

use bakawatch::app::build_app;
use bakawatch::cli::Cli;
use bakawatch_ratelimit::metrics::RateLimitMetrics;
use bakawatch_realtime::hub::RoomHub;

/// An OTLP endpoint nothing listens on: bind a port, then release it.
async fn closed_otlp_endpoint() -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    format!("http://127.0.0.1:{port}")
}

/// Serve the assembled router on a loopback port.
async fn serve_assembled(otlp_endpoint: &str) -> SocketAddr {
    let url = bakawatch_store::test_helpers::valkey_test_url();
    let store = bakawatch_store::test_helpers::live_store().await;
    let otlp_flag = format!("--otel-exporter-otlp-endpoint={otlp_endpoint}");
    let serve = Cli::try_parse_from([
        "bakawatch",
        "--valkey-url",
        url.as_str(),
        otlp_flag.as_str(),
    ])
    .expect("test config args")
    .serve
    .settings()
    .expect("test serve settings");
    let ws_config = bakawatch_api::ws_config::ws_config(
        &serve.auth,
        &serve.realtime,
        &serve.media,
        &serve.store,
    );
    let hub = RoomHub::new(store.clone()).with_serve_config(ws_config.clone());
    let app = build_app(
        &serve,
        &ws_config,
        &store,
        None,
        &hub,
        &RateLimitMetrics::new(),
    )
    .expect("assembled router builds");
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .unwrap();
    });
    addr
}

/// Assert an error answer is a problem body with a `bakawatch:problem:` type.
async fn assert_problem(response: reqwest::Response) {
    let status = response.status();
    assert!(
        status.is_client_error() || status.is_server_error(),
        "expected an error answer, got {status}"
    );
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    assert!(
        content_type.starts_with("application/problem+json"),
        "{status}: content-type was {content_type:?}"
    );
    let body: serde_json::Value = response.json().await.expect("problem JSON body");
    let problem_type = body["type"].as_str().unwrap_or_default();
    assert!(
        problem_type.starts_with("bakawatch:problem:"),
        "{status}: type was {problem_type:?}"
    );
    assert_eq!(body["status"], serde_json::json!(status.as_u16()));
}

fn client() -> reqwest::Client {
    reqwest::Client::builder().no_proxy().build().unwrap()
}

#[tokio::test]
async fn spa_root_post_answers_problem_json() {
    let addr = serve_assembled(&closed_otlp_endpoint().await).await;
    let response = client()
        .post(format!("http://{addr}/"))
        .body("x")
        .send()
        .await
        .unwrap();
    assert_problem(response).await;
}

#[tokio::test]
async fn failed_otlp_upstream_answers_problem_json() {
    let addr = serve_assembled(&closed_otlp_endpoint().await).await;
    let response = client()
        .post(format!("http://{addr}/api/otlp/v1/traces"))
        .header(reqwest::header::CONTENT_TYPE, "application/x-protobuf")
        .body(vec![0_u8; 8])
        .send()
        .await
        .unwrap();
    assert_problem(response).await;
}
