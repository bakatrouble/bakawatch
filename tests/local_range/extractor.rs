//! The anonymous viewer governor keys on the `uid` query parameter.

use bakawatch_api::routes::local::gate::LocalViewerExtractor;

#[test]
fn viewer_extractor_keys_on_uid() {
    use tower_governor::key_extractor::KeyExtractor as _;
    let req = http::Request::builder()
        .uri("/api/media/local/m1?vt=abc&uid=u-1")
        .body(())
        .unwrap();
    assert_eq!(
        LocalViewerExtractor.extract(&req).unwrap(),
        "u-1".to_owned()
    );
    let missing = http::Request::builder()
        .uri("/api/media/local/m1?vt=abc")
        .body(())
        .unwrap();
    assert!(LocalViewerExtractor.extract(&missing).is_err());
}
