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
    let span = tracing::info_span!(
        "http.server",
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
fn room_slug_for_route(route: &str, path: &str) -> Option<String> {
    if route != "/api/rooms/{id}" {
        return None;
    }
    path.rsplit('/')
        .next()
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn room_slug_for_route_only_rooms_delete() {
        let slug = "breathlessly-affable-adjutant";
        assert_eq!(
            room_slug_for_route("/api/rooms/{id}", &format!("/api/rooms/{slug}")),
            Some(slug.to_owned())
        );
        // Any other template keeps the span's `room` empty: those segments
        // are media ids, tokens, keys, or uids, never room slugs.
        for route in [
            "unknown",
            "/api/health",
            "/api/media/local/{id}",
            "/api/media/proxy/{token}",
            "/api/thumbnails/{key}",
            "/api/admin/users/{uid}",
        ] {
            assert_eq!(
                room_slug_for_route(route, "/api/media/local/abc"),
                None,
                "{route}"
            );
        }
    }
}
