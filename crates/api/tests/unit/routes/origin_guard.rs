use axum::http::StatusCode;
use axum::{Router, middleware, routing::get};
use tower::ServiceExt as _;

use bakawatch_api::routes::transport::origin_guard::*;

const DOMAIN: Option<&str> = Some("sync.example.com");

fn app_for(domain: Option<&str>) -> Router {
    async fn ok() -> &'static str {
        "ok"
    }
    let guard = OriginGuard::from_public_domain(domain);
    Router::new()
        .route(
            "/api/test",
            get(ok)
                .post(ok)
                .put(ok)
                .patch(ok)
                .delete(ok)
                .options(ok)
                .head(ok),
        )
        .route("/api/ws", get(ok))
        .route("/api/otlp/v1/traces", get(ok).post(ok))
        .layer(middleware::from_fn_with_state(guard, guard_middleware))
}

async fn status_of(
    app: Router,
    method: &str,
    uri: &str,
    headers: &[(&str, &str)],
) -> (StatusCode, serde_json::Value) {
    let mut builder = axum::http::Request::builder().method(method).uri(uri);
    for (k, v) in headers {
        builder = builder.header(*k, *v);
    }
    let res = app
        .oneshot(builder.body(axum::body::Body::empty()).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let bytes = axum::body::to_bytes(res.into_body(), 64 * 1024)
        .await
        .unwrap();
    let body = if bytes.is_empty() {
        serde_json::Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null)
    };
    (status, body)
}

#[test]
fn public_domain_scheme_rule() {
    assert_eq!(
        expected_origin(Some("sync.example.com")).as_deref(),
        Some("https://sync.example.com")
    );
    assert_eq!(
        expected_origin(Some("https://sync.example.com")).as_deref(),
        Some("https://sync.example.com")
    );
    assert_eq!(
        expected_origin(Some("http://localhost:3000")).as_deref(),
        Some("http://localhost:3000")
    );
    assert_eq!(expected_origin(None), None);
    assert_eq!(expected_origin(Some("   ")), None);
}

#[tokio::test]
async fn post_matching_origin_passes() {
    let (status, _) = status_of(
        app_for(DOMAIN),
        "POST",
        "/api/test",
        &[("origin", "https://sync.example.com")],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn post_foreign_origin_rejected() {
    let (status, body) = status_of(
        app_for(DOMAIN),
        "POST",
        "/api/test",
        &[("origin", "https://evil.example")],
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"], "forbidden");
    assert_eq!(body["type"], "bakawatch:problem:forbidden");
    assert!(body["detail"].is_string());
}

#[tokio::test]
async fn post_matching_referer_passes() {
    let (status, _) = status_of(
        app_for(DOMAIN),
        "POST",
        "/api/test",
        &[("referer", "https://sync.example.com/rooms/1")],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn post_foreign_referer_rejected() {
    let (status, body) = status_of(
        app_for(DOMAIN),
        "POST",
        "/api/test",
        &[("referer", "https://evil.example/x")],
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"], "forbidden");
}

#[tokio::test]
async fn post_no_origin_no_referer_passes() {
    let (status, _) = status_of(app_for(DOMAIN), "POST", "/api/test", &[]).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn get_foreign_origin_passes() {
    let (status, _) = status_of(
        app_for(DOMAIN),
        "GET",
        "/api/test",
        &[("origin", "https://evil.example")],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn put_patch_delete_foreign_origin_rejected() {
    for method in ["PUT", "PATCH", "DELETE"] {
        let (status, body) = status_of(
            app_for(DOMAIN),
            method,
            "/api/test",
            &[("origin", "https://evil.example")],
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method}");
        assert_eq!(body["error"], "forbidden", "{method}");
    }
}

#[tokio::test]
async fn ws_route_not_blocked() {
    let (status, _) = status_of(
        app_for(DOMAIN),
        "GET",
        "/api/ws",
        &[("origin", "https://evil.example")],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn otlp_proxy_not_blocked() {
    let (status, _) = status_of(
        app_for(DOMAIN),
        "POST",
        "/api/otlp/v1/traces",
        &[("origin", "https://evil.example")],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn unset_public_domain_disables_guard() {
    let (status, _) = status_of(
        app_for(None),
        "POST",
        "/api/test",
        &[("origin", "https://evil.example")],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}
