//! Axum middleware: one `http.server` span per request.

use axum::extract::{MatchedPath, Request};
use axum::middleware::Next;
use axum::response::Response;

/// Axum middleware: one `http.server` span per request carrying the method,
///
/// the matched route template (or `unknown`, never the raw path), the room
/// slug when the route template names one (`/api/rooms/{id}`), and status.
/// `room` stays empty on every other route: those templates carry media ids,
/// proxy tokens, or thumbnail keys, never room slugs.
pub async fn http_span_middleware(req: Request, next: Next) -> Response {
    use tracing::Instrument as _;
    let method = req.method().to_string();
    let route = req
        .extensions()
        .get::<MatchedPath>()
        .map_or_else(|| "unknown".to_owned(), |m| m.as_str().to_owned());
    let room = room_slug_for_route(&route, req.uri().path());
    // The Sentry transaction is named `GET /api/rooms/{id}` and continues the
    // browser's trace when the request carries a `sentry-trace` header.
    let trace = req
        .headers()
        .get("sentry-trace")
        .and_then(|value| value.to_str().ok());
    let span = tracing::info_span!(
        "http.server",
        sentry.name = %format!("{method} {route}"),
        sentry.op = "http.server",
        sentry.trace = trace,
        http_method = %method,
        http_route = %route,
        room = tracing::field::Empty,
        http_status = tracing::field::Empty
    );
    if let Some(slug) = room.as_deref() {
        span.record("room", slug);
    }
    let response = next.run(req).instrument(span.clone()).await;
    span.record("http_status", response.status().as_u16());
    response
}

/// The room slug for a request whose route template names one. Only
/// `/api/rooms/{id}` (room deletion) carries a room slug; every other
/// template carries a media id, proxy token, thumbnail key, or uid, so this
/// returns `None` and the `http.server` span keeps `room` empty there.
pub fn room_slug_for_route(route: &str, path: &str) -> Option<String> {
    if route != "/api/rooms/{id}" {
        return None;
    }
    path.rsplit('/')
        .next()
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}
