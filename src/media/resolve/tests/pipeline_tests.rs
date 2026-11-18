#[tokio::test]
async fn native_youtube_path_skips_ytdlp() {
    let allow = AllowList::empty();
    let dns = FakeDns;
    let (extractor, called) = FakeExtractor::ok(vec![progressive(720)]);
    let cors = CorsProbe::new(FakeProbe {
        verdict: Verdict::Unreachable,
    });
    let resolved = resolve_media_source(input(
        "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
        &allow,
        &dns,
        &extractor,
        &cors,
        false,
    ))
    .await
    .expect("native resolves");
    assert!(!called.load(Ordering::SeqCst));
    assert_eq!(resolved.source_kind, SourceKind::Native);
    assert_eq!(resolved.playback_mode, PlaybackMode::Direct);
    assert_eq!(resolved.text_tracks, Vec::new());
}

#[tokio::test]
async fn force_ytdlp_runs_extractor_for_native() {
    let allow = AllowList::empty();
    let dns = FakeDns;
    let (extractor, called) = FakeExtractor::ok(vec![progressive(720)]);
    let cors = CorsProbe::new(FakeProbe {
        verdict: Verdict::Allowed,
    });
    let resolved = resolve_media_source(input(
        "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
        &allow,
        &dns,
        &extractor,
        &cors,
        true,
    ))
    .await
    .expect("forced extract resolves");
    assert!(called.load(Ordering::SeqCst));
    assert_eq!(resolved.source_kind, SourceKind::Extracted);
}

#[tokio::test]
async fn ssrf_blocks_private_literal_before_extract() {
    let allow = AllowList::empty();
    let dns = FakeDns;
    let (extractor, called) = FakeExtractor::ok(vec![progressive(720)]);
    let cors = CorsProbe::new(FakeProbe {
        verdict: Verdict::Allowed,
    });
    let err = resolve_media_source(input(
        "http://127.0.0.1:8096/videos/x",
        &allow,
        &dns,
        &extractor,
        &cors,
        false,
    ))
    .await
    .expect_err("loopback is blocked");
    assert!(matches!(err, ResolveFailure::SsrfBlocked(_)));
    assert!(!called.load(Ordering::SeqCst));
}

#[tokio::test]
async fn ssrf_blocks_resolved_private_ip() {
    let allow = AllowList::empty();
    let dns = FakeDns;
    let (extractor, called) = FakeExtractor::ok(vec![progressive(720)]);
    let cors = CorsProbe::new(FakeProbe {
        verdict: Verdict::Allowed,
    });
    let err = resolve_media_source(input(
        "https://resolved-private.test/v.mp4",
        &allow,
        &dns,
        &extractor,
        &cors,
        false,
    ))
    .await
    .expect_err("resolved private IP is blocked");
    assert!(matches!(err, ResolveFailure::SsrfBlocked(_)));
    assert!(!called.load(Ordering::SeqCst));
}

#[tokio::test]
async fn ts_progressive_is_rejected() {
    let allow = AllowList::empty();
    let dns = FakeDns;
    let (extractor, called) = FakeExtractor::ok(vec![progressive(720)]);
    let cors = CorsProbe::new(FakeProbe {
        verdict: Verdict::Allowed,
    });
    let err = resolve_media_source(input(
        "https://cdn.example/stream.ts",
        &allow,
        &dns,
        &extractor,
        &cors,
        false,
    ))
    .await
    .expect_err("ts progressive is rejected");
    assert_eq!(err, ResolveFailure::UnsupportedFormat);
    assert!(!called.load(Ordering::SeqCst));
}

#[tokio::test]
async fn relay_for_soundcloud_despite_cors_allowed() {
    let allow = AllowList::empty();
    let dns = FakeDns;
    let (extractor, _) = FakeExtractor::ok(vec![progressive(720)]);
    let cors = CorsProbe::new(FakeProbe {
        verdict: Verdict::Allowed,
    });
    let resolved = resolve_media_source(input(
        "https://soundcloud.com/artist/track",
        &allow,
        &dns,
        &extractor,
        &cors,
        false,
    ))
    .await
    .expect("soundcloud resolves");
    assert_eq!(resolved.playback_mode, PlaybackMode::Relay);
}

#[tokio::test]
async fn relay_when_cors_blocked() {
    let allow = AllowList::empty();
    let dns = FakeDns;
    let (extractor, _) = FakeExtractor::ok(vec![progressive(720)]);
    let cors = CorsProbe::new(FakeProbe {
        verdict: Verdict::Blocked,
    });
    let resolved = resolve_media_source(input(
        "https://example.com/watch?v=abc123",
        &allow,
        &dns,
        &extractor,
        &cors,
        false,
    ))
    .await
    .expect("blocked resolves to relay");
    assert_eq!(resolved.playback_mode, PlaybackMode::Relay);
}

#[tokio::test]
async fn direct_when_cors_allowed() {
    let allow = AllowList::empty();
    let dns = FakeDns;
    let (extractor, _) = FakeExtractor::ok(vec![progressive(720)]);
    let cors = CorsProbe::new(FakeProbe {
        verdict: Verdict::Allowed,
    });
    let resolved = resolve_media_source(input(
        "https://example.com/watch?v=abc123",
        &allow,
        &dns,
        &extractor,
        &cors,
        false,
    ))
    .await
    .expect("allowed resolves direct");
    assert_eq!(resolved.playback_mode, PlaybackMode::Direct);
    assert_eq!(resolved.title, "Fake Video");
    assert_eq!(resolved.duration_secs, Some(120));
}

#[tokio::test]
async fn extract_failure_is_metadata_failed() {
    let allow = AllowList::empty();
    let dns = FakeDns;
    let (extractor, _) = FakeExtractor::failing();
    let cors = CorsProbe::new(FakeProbe {
        verdict: Verdict::Allowed,
    });
    let err = resolve_media_source(input(
        "https://example.com/watch?v=abc123",
        &allow,
        &dns,
        &extractor,
        &cors,
        false,
    ))
    .await
    .expect_err("extract failure surfaces");
    assert!(matches!(err, ResolveFailure::MetadataFailed(_)));
}
