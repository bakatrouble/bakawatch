use bakawatch_telemetry::http_span::*;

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
