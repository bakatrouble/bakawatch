use super::*;

#[tokio::test]
async fn native_youtube_always_runs_ytdlp() {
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
    ))
    .await
    .expect("native resolves");
    assert!(called.load(Ordering::SeqCst));
    assert_eq!(resolved.source_kind, SourceKind::Extracted);
    assert_eq!(resolved.text_tracks, Vec::new());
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
    ))
    .await
    .expect("allowed resolves direct");
    assert_eq!(resolved.playback_mode, PlaybackMode::Direct);
    assert_eq!(resolved.title, "Fake Video");
    assert_eq!(resolved.duration_secs, Some(120));
}

#[tokio::test]
async fn resolved_carries_author_from_extract() {
    let allow = AllowList::empty();
    let dns = FakeDns;
    let (mut extractor, _) = FakeExtractor::ok(vec![progressive(720)]);
    extractor.author = Some("Some Channel".to_owned());
    let cors = CorsProbe::new(FakeProbe {
        verdict: Verdict::Allowed,
    });
    let resolved = resolve_media_source(input(
        "https://example.com/watch?v=abc123",
        &allow,
        &dns,
        &extractor,
        &cors,
    ))
    .await
    .expect("author resolves");
    assert_eq!(resolved.author, Some("Some Channel".to_owned()));
}

#[tokio::test]
async fn resolved_author_absent_without_extractor_author() {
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
    ))
    .await
    .expect("resolves");
    assert_eq!(resolved.author, None);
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
    ))
    .await
    .expect_err("extract failure surfaces");
    assert!(matches!(err, ResolveFailure::MetadataFailed(_)));
}

/// YouTube split-AV shapes through the yt-dlp crate: explicit `none`
/// codecs arrive as `None` (itag 270 video-only, itag 233 audio-only).
fn crate_hls_video(id: &str, height: u32) -> FormatInfo {
    FormatInfo {
        format_id: id.to_owned(),
        url: Some(format!("https://cdn.example/{id}/playlist/index.m3u8")),
        ext: "mp4".to_owned(),
        height: Some(height),
        width: Some(height * 16 / 9),
        video_codec: Some("avc1.640028".to_owned()),
        audio_codec: None,
        filesize: None,
        language: None,
        format_note: None,
        audio_is_default: false,
    }
}

fn crate_hls_audio(id: &str) -> FormatInfo {
    FormatInfo {
        format_id: id.to_owned(),
        url: Some(format!("https://cdn.example/{id}/playlist/index.m3u8")),
        ext: "mp4".to_owned(),
        height: None,
        width: None,
        video_codec: None,
        audio_codec: None,
        filesize: None,
        language: None,
        format_note: None,
        audio_is_default: false,
    }
}

#[tokio::test]
async fn youtube_split_av_resolves_to_paired_master_anchor() {
    let allow = AllowList::empty();
    let dns = FakeDns;
    let (extractor, _) = FakeExtractor::ok(vec![
        crate_hls_video("v720", 720),
        crate_hls_video("v1080", 1080),
        crate_hls_audio("a233"),
        progressive(360),
    ]);
    // Unreachable CORS proves the paired relay path skips the browser probe.
    let cors = CorsProbe::new(FakeProbe {
        verdict: Verdict::Unreachable,
    });
    let resolved = resolve_media_source(input(
        "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
        &allow,
        &dns,
        &extractor,
        &cors,
    ))
    .await
    .expect("split AV resolves");
    assert_eq!(resolved.playback_mode, PlaybackMode::Relay);
    let paired = resolved.paired_hls.as_ref().expect("paired master");
    // The playable URL is the paired anchor (tallest video child), never the
    // ladder leftover and never the audio-only manifest.
    assert_eq!(resolved.playable_url, paired.videos[0].src);
    assert!(resolved.playable_url.contains("v1080"));
    assert_ne!(resolved.playable_url, paired.audios[0].src);
    assert_eq!(resolved.default_stream_id.as_deref(), Some("auto"));
    let auto = resolved.streams.first().expect("auto stream");
    assert_eq!(auto.id, "auto");
    assert!(auto.adaptive);
    assert!(
        resolved
            .streams
            .iter()
            .all(|s| s.src != paired.audios[0].src),
        "audio-only manifest is not selectable"
    );
    assert!(
        paired
            .master_playlist
            .contains("CODECS=\"avc1.640028,mp4a.40.2\"")
    );
}

#[tokio::test]
async fn audio_only_hls_never_surfaces() {
    // No video rung, so no pairing; the audio-only manifest must never
    // become the playable stream (fail-closed to the input-URL fallback
    // instead of playing black video).
    let allow = AllowList::empty();
    let dns = FakeDns;
    let audio = crate_hls_audio("a233");
    let audio_src = audio.url.clone().expect("audio src");
    let (extractor, _) = FakeExtractor::ok(vec![audio]);
    let cors = CorsProbe::new(FakeProbe {
        verdict: Verdict::Allowed,
    });
    let resolved = resolve_media_source(input(
        "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
        &allow,
        &dns,
        &extractor,
        &cors,
    ))
    .await
    .expect("fallback resolves");
    assert_ne!(resolved.playable_url, audio_src);
    assert!(resolved.paired_hls.is_none());
    assert!(
        resolved.streams.iter().all(|s| s.src != audio_src),
        "audio-only manifest is not selectable"
    );
}
