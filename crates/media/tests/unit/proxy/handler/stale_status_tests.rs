use bakawatch_media::proxy::handler::is_stale_upstream_status;

#[test]
fn dead_signed_url_statuses_are_stale() {
    for status in [401, 403, 404, 410] {
        assert!(is_stale_upstream_status(status), "{status}");
    }
}

#[test]
fn other_upstream_statuses_are_not_stale() {
    for status in [200, 206, 416, 429, 500, 502] {
        assert!(!is_stale_upstream_status(status), "{status}");
    }
}
