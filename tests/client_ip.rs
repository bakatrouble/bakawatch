//! Trusted-proxy client-IP resolution through the assembled API router
//!: the login throttle, the per-IP governor limit, and the
//! local-media viewer binding all key on the same resolved client address.
//!
//! Live Valkey through `live_store()`; no stand-ins. Requests run through
//! `build_api_router` + `surface`, the production composition minus the
//! binary's WS and OTLP mounts.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::dbg_macro,
    clippy::todo,
    clippy::unimplemented,
    reason = "test code: panics and dbg output are the failure report"
)]

use std::net::{IpAddr, SocketAddr};

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use http::{Method, Request, StatusCode};
use tower::ServiceExt as _;

use bakawatch_api::config::{ApiArgs, ApiConfig};
use bakawatch_api::ws_config::ws_config;
use bakawatch_auth::config::AuthArgs;
use bakawatch_media::config::MediaArgs;
use bakawatch_media::local::viewer::issue_viewer_capability;
use bakawatch_ratelimit::http::PROXY_IP_BURST;
use bakawatch_ratelimit::metrics::RateLimitMetrics;
use bakawatch_realtime::config::RealtimeArgs;
use bakawatch_realtime::hub::RoomHub;
use bakawatch_store::Store;
use bakawatch_store::config::StoreArgs;
use bakawatch_store::repos::media::LocalMediaMeta;
use bakawatch_store::repos::throttles::LOGIN_MAX_FAILS_PER_IP;
use bakawatch_telemetry::config::TelemetryArgs;

const PROXY: &str = "10.0.0.2";
const TRUSTED: &str = "10.0.0.0/8";
const MEDIA: &str = "m1";
const ROOM: &str = "room-cip";
const OWNER: &str = "owner-cip";
const VIEWER: &str = "viewer-cip";

fn ip(text: &str) -> IpAddr {
    text.parse().unwrap()
}

/// The assembled `/api` surface with `trusted` proxies configured.
async fn app(trusted: &[&str]) -> (Router, Store) {
    let store = bakawatch_store::test_helpers::live_store().await;
    let api_args = ApiArgs {
        trusted_proxies: trusted.iter().map(|s| (*s).to_owned()).collect(),
        ..ApiArgs::default()
    };
    let auth = AuthArgs {
        local_auth_enabled: true,
        ..AuthArgs::default()
    };
    let media = MediaArgs::default();
    let ws = ws_config(
        &auth,
        &RealtimeArgs::default(),
        &media,
        &StoreArgs::default(),
    );
    let hub = RoomHub::new(store.clone()).with_serve_config(ws.clone());
    let config = ApiConfig {
        api: api_args.clone(),
        auth,
        media,
        telemetry: TelemetryArgs::default(),
    };
    let api = config
        .build_api_router(
            &ws,
            &store,
            None,
            &hub,
            &RateLimitMetrics::new(),
            Router::new(),
        )
        .expect("router builds");
    (api_args.surface(api), store)
}

/// One request from socket peer `peer`, optionally with `X-Forwarded-For`.
async fn send(
    app: &Router,
    method: Method,
    uri: &str,
    peer: IpAddr,
    forwarded_for: Option<&str>,
    body: Body,
) -> StatusCode {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(value) = forwarded_for {
        builder = builder.header("x-forwarded-for", value);
    }
    if body_is_json(uri) {
        builder = builder.header("content-type", "application/json");
    }
    let mut req = builder.body(body).unwrap();
    req.extensions_mut()
        .insert(ConnectInfo(SocketAddr::new(peer, 4433)));
    app.clone().oneshot(req).await.unwrap().status()
}

fn body_is_json(uri: &str) -> bool {
    uri.ends_with("/auth/login")
}

/// A failed login for `username` from `peer` / `forwarded_for`.
async fn failed_login(
    app: &Router,
    username: &str,
    peer: IpAddr,
    forwarded_for: Option<&str>,
) -> StatusCode {
    let body = format!(r#"{{"username":"{username}","password":"wrong-password-1"}}"#);
    send(
        app,
        Method::POST,
        "/api/auth/login",
        peer,
        forwarded_for,
        Body::from(body),
    )
    .await
}

/// Exhaust the per-IP login cap for `peer` / `forwarded_for` with a fresh
/// username each time (so the per-user cap never fires), then return the
/// status of the next attempt.
async fn exhaust_login_ip(app: &Router, peer: IpAddr, forwarded_for: &str) -> StatusCode {
    for n in 0..LOGIN_MAX_FAILS_PER_IP {
        let status = failed_login(
            app,
            &format!("user-{forwarded_for}-{n}"),
            peer,
            Some(forwarded_for),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
    failed_login(
        app,
        &format!("probe-{forwarded_for}"),
        peer,
        Some(forwarded_for),
    )
    .await
}

#[tokio::test]
async fn trusted_proxy_gives_each_forwarded_client_its_own_login_throttle() {
    let (app, _store) = app(&[TRUSTED]).await;
    // Client A reaches the per-IP cap through the trusted proxy.
    assert_eq!(
        exhaust_login_ip(&app, ip(PROXY), "203.0.113.10").await,
        StatusCode::TOO_MANY_REQUESTS
    );
    // Client B, behind the same proxy, is still allowed.
    assert_eq!(
        failed_login(&app, "bob-fresh", ip(PROXY), Some("203.0.113.20")).await,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn untrusted_peer_forwarded_for_is_ignored_by_login_throttle() {
    let (app, _store) = app(&[TRUSTED]).await;
    // The peer 198.51.100.7 is not a trusted proxy: every attempt counts
    // against the socket address, whatever X-Forwarded-For claims.
    let attacker = ip("198.51.100.7");
    for n in 0..LOGIN_MAX_FAILS_PER_IP {
        let claimed = format!("203.0.113.{}", 100 + n);
        assert_eq!(
            failed_login(&app, &format!("spray-{n}"), attacker, Some(&claimed)).await,
            StatusCode::UNAUTHORIZED
        );
    }
    assert_eq!(
        failed_login(&app, "spray-last", attacker, Some("203.0.113.250")).await,
        StatusCode::TOO_MANY_REQUESTS
    );
}

#[tokio::test]
async fn trusted_proxy_gives_each_forwarded_client_its_own_rate_limit_bucket() {
    let (app, _store) = app(&[TRUSTED]).await;
    let proxy = ip(PROXY);
    // Client A: drive its per-IP bucket to empty (cap-sized loop with a
    // margin for refill). Unique tokens keep the per-token limit out of it.
    let mut denied = false;
    for n in 0..(PROXY_IP_BURST + 500) {
        let status = send(
            &app,
            Method::GET,
            &format!("/api/media/proxy/tok-a-{n}"),
            proxy,
            Some("203.0.113.30"),
            Body::empty(),
        )
        .await;
        if status == StatusCode::TOO_MANY_REQUESTS {
            denied = true;
            break;
        }
    }
    assert!(denied, "client A never reached its per-IP limit");
    // Client B, same proxy, fresh bucket.
    let status = send(
        &app,
        Method::GET,
        "/api/media/proxy/tok-b",
        proxy,
        Some("203.0.113.31"),
        Body::empty(),
    )
    .await;
    assert_ne!(status, StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn untrusted_peer_forwarded_for_is_ignored_by_rate_limit() {
    let (app, _store) = app(&[TRUSTED]).await;
    let attacker = ip("198.51.100.8");
    // Rotating X-Forwarded-For from an untrusted peer shares one bucket.
    let mut denied = false;
    for n in 0..(PROXY_IP_BURST + 500) {
        let claimed = format!("203.0.113.{}", n % 250);
        let status = send(
            &app,
            Method::GET,
            &format!("/api/media/proxy/tok-u-{n}"),
            attacker,
            Some(&claimed),
            Body::empty(),
        )
        .await;
        if status == StatusCode::TOO_MANY_REQUESTS {
            denied = true;
            break;
        }
    }
    assert!(
        denied,
        "rotating headers from an untrusted peer must not escape its bucket"
    );
}

/// A ready local file whose owner is not connected, so a capability-valid
/// read answers `410` (after the viewer binding is checked) and never waits
/// on a provider.
async fn seed_local_media(store: &Store) -> String {
    store
        .media
        .meta_put(&LocalMediaMeta {
            id: MEDIA.to_owned(),
            room_id: ROOM.to_owned(),
            owner_user_id: OWNER.to_owned(),
            name: "clip.mp4".to_owned(),
            size_bytes: Some(4096),
            content_type: Some("video/mp4".to_owned()),
            ready: true,
        })
        .await
        .unwrap();
    store.media.owner_add(ROOM, OWNER, MEDIA).await.unwrap();
    issue_viewer_capability(store, ROOM, VIEWER).await.unwrap()
}

#[tokio::test]
async fn trusted_proxy_binds_viewer_capability_to_forwarded_client() {
    let (app, store) = app(&[TRUSTED]).await;
    let vt = seed_local_media(&store).await;
    let uri = format!("/api/media/local/{MEDIA}?vt={vt}&uid={VIEWER}");
    let proxy = ip(PROXY);
    // First use binds the capability to client A (provider offline: 410).
    let first = send(
        &app,
        Method::GET,
        &uri,
        proxy,
        Some("203.0.113.40"),
        Body::empty(),
    )
    .await;
    assert_eq!(first, StatusCode::GONE);
    // The same capability from client B is refused: the binding is per client.
    let other = send(
        &app,
        Method::GET,
        &uri,
        proxy,
        Some("203.0.113.41"),
        Body::empty(),
    )
    .await;
    assert_eq!(other, StatusCode::FORBIDDEN);
    // Client A keeps working.
    let again = send(
        &app,
        Method::GET,
        &uri,
        proxy,
        Some("203.0.113.40"),
        Body::empty(),
    )
    .await;
    assert_eq!(again, StatusCode::GONE);
}
