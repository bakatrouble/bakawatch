//! Error mapping: upstream failures become clear, key-free messages.

use super::*;

use bakawatch_media::model::{ResolveFailure, ResolvedMedia};

fn failure_text(result: Result<ResolvedMedia, ResolveFailure>) -> ResolveFailure {
    match result {
        Err(failure) => failure,
        Ok(_) => panic!("expected a failure"),
    }
}

#[tokio::test]
async fn upstream_failures_map_to_clear_messages() {
    let base = serve().await;
    let good = jf(&base, KEY);
    let wrong_key = jf(&base, "WRONG-KEY-zzz");

    let missing = failure_text((link(&good, MISSING)).resolve_link().await);
    assert!(matches!(&missing, ResolveFailure::MetadataFailed(m) if m.contains("not found")));

    let rejected = failure_text((link(&wrong_key, EP)).resolve_link().await);
    assert!(
        matches!(&rejected, ResolveFailure::MetadataFailed(m) if m.contains("API key")),
        "{rejected:?}"
    );

    let series = failure_text((link(&good, SERIES)).resolve_link().await);
    assert!(matches!(&series, ResolveFailure::MetadataFailed(m) if m.contains("playlist")));

    let book = failure_text((link(&good, BOOK)).resolve_link().await);
    assert!(
        matches!(&book, ResolveFailure::MetadataFailed(m) if m == "unsupported Jellyfin item type: Book"),
        "{book:?}"
    );

    let unreachable = jf("http://127.0.0.1:1", KEY);
    let down = failure_text((link(&unreachable, EP)).resolve_link().await);
    assert!(
        matches!(down, ResolveFailure::SourceUnreachable(_)),
        "{down:?}"
    );

    for failure in [&missing, &rejected, &series, &book, &down] {
        let text = failure.to_string();
        assert!(!text.contains(KEY), "key in message: {text}");
        assert!(!text.contains("WRONG-KEY"), "key in message: {text}");
        assert!(!text.contains("api_key"), "query in message: {text}");
    }
}
