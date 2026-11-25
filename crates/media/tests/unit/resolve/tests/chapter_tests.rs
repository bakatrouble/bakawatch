// Extractor chapters reach the resolved item: the yt-dlp JSON fixture is
// parsed by the crate's own model, then resolved through the pipeline.

use super::*;
use bakawatch_schema::room::PlaylistChapter;

fn fixture_chapters() -> Vec<Chapter> {
    let raw = include_str!("../../../../tests/fixtures/youtube_chapters.json");
    let parsed: serde_json::Value = serde_json::from_str(raw).expect("fixture parses");
    serde_json::from_value(parsed["chapters"].clone()).expect("chapters parse")
}

#[tokio::test]
async fn extractor_chapters_reach_the_resolved_item() {
    let allow = AllowList::empty();
    let dns = FakeDns;
    let (mut extractor, _) = FakeExtractor::ok(vec![progressive(720)]);
    extractor.chapters = fixture_chapters();
    let cors = CorsProbe::new(FakeProbe {
        verdict: Verdict::Allowed,
    });
    let resolved = resolve_media_source(input(
        "https://example.com/watch?v=chap0000001",
        &allow,
        &dns,
        &extractor,
        &cors,
    ))
    .await
    .expect("resolves");
    assert_eq!(
        resolved.chapters,
        vec![
            PlaylistChapter {
                start_ms: 0,
                end_ms: 40_000,
                title: "Intro".to_owned(),
            },
            PlaylistChapter {
                start_ms: 40_000,
                end_ms: 90_500,
                title: "Main part".to_owned(),
            },
            PlaylistChapter {
                start_ms: 90_500,
                end_ms: 120_000,
                title: "Outro".to_owned(),
            },
        ]
    );
}

#[tokio::test]
async fn single_extractor_chapter_is_no_chapter_list() {
    let allow = AllowList::empty();
    let dns = FakeDns;
    let (mut extractor, _) = FakeExtractor::ok(vec![progressive(720)]);
    extractor.chapters = fixture_chapters().into_iter().take(1).collect();
    let cors = CorsProbe::new(FakeProbe {
        verdict: Verdict::Allowed,
    });
    let resolved = resolve_media_source(input(
        "https://example.com/watch?v=chap0000001",
        &allow,
        &dns,
        &extractor,
        &cors,
    ))
    .await
    .expect("resolves");
    assert!(resolved.chapters.is_empty());
}
