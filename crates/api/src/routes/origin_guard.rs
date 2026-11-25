//! CSRF origin guard for state-changing HTTP routes.
//!
//! Browsers attach cookies (`SameSite=Lax`) to top-level navigations, so a
//! malicious site can trigger an authenticated `POST`/`PUT`/`PATCH`/`DELETE`
//! with the victim's session. The guard rejects such requests when the
//! `Origin` header names a different origin than the configured public
//! origin. `Origin` is absent on same-origin `GET` form posts in browsers
//! that omit it; non-browser clients (curl, the admin CLI) send neither `Origin`
//! nor `Referer`, so requests with both headers absent are allowed.
//!
//! The expected origin comes from `PUBLIC_DOMAIN` with the same scheme rule
//! as the session cookie ([`crate::session::cookie_secure`]): a
//! schemeless value means `https`, an explicit `http://` value is honoured.
//! When `PUBLIC_DOMAIN` is unset (local development) the guard is off.

use axum::{
    extract::{Request, State},
    http::{Method, StatusCode},
    middleware::Next,
    response::Response,
};

use crate::routes::http_problem::problem_response;

/// State-changing methods subject to the check. `GET`, `HEAD` and `OPTIONS`
/// are never checked.
fn is_checked(method: &Method) -> bool {
    matches!(
        *method,
        Method::POST | Method::PUT | Method::PATCH | Method::DELETE
    )
}

/// Paths exempt from the check: the WebSocket upgrade (a `GET`, exempt by
/// method already) and the OTLP browser proxy, which browsers call
/// same-origin by construction.
fn is_exempt(path: &str) -> bool {
    path == "/api/ws" || path.starts_with("/api/otlp/")
}

/// Normalize `scheme://authority` (lowercased) out of an `Origin` value or
/// a `Referer` URL. Returns `None` when the value has no usable origin.
fn origin_of(value: &str) -> Option<String> {
    let value = value.trim();
    let (scheme, rest) = value.split_once("://")?;
    if scheme.is_empty() {
        return None;
    }
    let authority = rest
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .trim()
        .trim_end_matches(':');
    if authority.is_empty() {
        return None;
    }
    Some(format!(
        "{}://{}",
        scheme.to_ascii_lowercase(),
        authority.to_ascii_lowercase()
    ))
}

/// Normalize the configured `PUBLIC_DOMAIN` to an expected origin. A
/// schemeless value names the production host (served over TLS); an
/// explicit scheme (including `http://`) is honoured. `None` when unset,
/// blank, or unusable (the guard is then off).
#[must_use]
pub fn expected_origin(public_domain: Option<&str>) -> Option<String> {
    let domain = public_domain.map(str::trim).filter(|d| !d.is_empty())?;
    if domain.contains("://") {
        return origin_of(domain);
    }
    let authority = domain
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .trim()
        .trim_end_matches(':');
    if authority.is_empty() {
        return None;
    }
    Some(format!("https://{}", authority.to_ascii_lowercase()))
}

/// Log that the guard is on, with the origin it enforces.
fn log_guard_enabled(origin: &str) {
    tracing::info!("origin guard enabled for {origin}");
}

/// Log that the guard is off (local development).
fn log_guard_disabled() {
    tracing::info!("origin guard disabled: PUBLIC_DOMAIN unset or empty (local development)");
}

/// Origin-guard state: the expected public origin, or `None` (guard off).
#[derive(Debug, Clone)]
pub struct OriginGuard {
    expected: Option<String>,
}

impl OriginGuard {
    /// Build the guard from `PUBLIC_DOMAIN`, logging once at startup
    /// whether it is on (with the expected origin) or off.
    #[must_use]
    pub fn from_public_domain(public_domain: Option<&str>) -> Self {
        let expected = expected_origin(public_domain);
        if let Some(origin) = &expected {
            log_guard_enabled(origin);
        } else {
            log_guard_disabled();
        }
        Self { expected }
    }

    /// The expected origin, if the guard is on.
    #[must_use]
    pub fn expected(&self) -> Option<&str> {
        self.expected.as_deref()
    }
}

fn forbidden() -> Response {
    problem_response(
        StatusCode::FORBIDDEN,
        "forbidden",
        Some("cross-origin request rejected"),
    )
}

/// Compare one header (`Origin` or `Referer`) against the expected origin.
/// `None` when the header is absent, unreadable, or blank, so the caller
/// falls through to the next header.
fn header_matches(req: &Request, header: &str, expected: &str) -> Option<bool> {
    let value = req
        .headers()
        .get(header)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|v| !v.is_empty())?;
    Some(origin_of(value).is_some_and(|actual| actual == expected))
}

/// axum middleware: reject cross-origin state-changing requests with 403.
/// Install with `middleware::from_fn_with_state(guard, guard_middleware)`.
pub async fn guard_middleware(
    State(guard): State<OriginGuard>,
    req: Request,
    next: Next,
) -> Response {
    let Some(expected) = guard.expected.as_deref() else {
        return next.run(req).await;
    };
    if !is_checked(req.method()) || is_exempt(req.uri().path()) {
        return next.run(req).await;
    }
    let matches = header_matches(&req, axum::http::header::ORIGIN.as_str(), expected)
        .or_else(|| header_matches(&req, axum::http::header::REFERER.as_str(), expected));
    match matches {
        None | Some(true) => next.run(req).await,
        Some(false) => forbidden(),
    }
}

#[cfg(test)]
mod tests {
    use axum::{Router, middleware, routing::get};
    use tower::ServiceExt as _;

    use super::*;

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
}
