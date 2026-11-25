use super::*;

#[test]
fn ladder_and_format_args_share_the_cap() {
    assert_eq!(PLAYBACK_MAX_HEIGHT, 1080);
    let args = bakawatch_media::resolve::ladder::ytdlp_format_args(
        "https://example.com/v",
        PLAYBACK_MAX_HEIGHT,
    );
    assert!(args.iter().any(|a| a.contains("height<=1080")));
}

#[test]
fn selection_args_are_the_format_args_selection() {
    let selection = ytdlp_selection_args(PLAYBACK_MAX_HEIGHT);
    let full = ytdlp_format_args("https://example.com/v", PLAYBACK_MAX_HEIGHT);
    for flag in &selection {
        assert!(full.contains(flag), "full dump args miss {flag}");
    }
    assert!(selection.iter().any(|a| a.contains("height<=1080")));
    assert!(selection.iter().any(|a| a.contains("res:1080")));
    assert!(!selection.iter().any(|a| a.contains("1440")));
}

#[tokio::test]
async fn resolver_passes_1080_capped_args_to_extract() {
    let allow = AllowList::empty();
    let dns = FakeDns;
    let (extractor, _, seen_args) = FakeExtractor::ok_with_args(vec![progressive(720)]);
    let cors = CorsProbe::new(FakeProbe {
        verdict: Verdict::Allowed,
    });
    resolve_media_source(input(
        "https://example.com/watch?v=abc123",
        &allow,
        &dns,
        &extractor,
        &cors,
    ))
    .await
    .expect("extract resolves");
    let seen = seen_args.lock().unwrap().clone();
    assert_eq!(seen, ytdlp_selection_args(PLAYBACK_MAX_HEIGHT));
    assert!(!seen.iter().any(|a| a.contains("1440")));
}

fn subtitle(lang: &str, automatic: bool) -> Subtitle {
    Subtitle {
        language_code: Some(lang.to_owned()),
        language_name: Some(format!("{lang}-name")),
        url: format!("https://timedtext.example/{lang}.vtt"),
        extension: Extension::Vtt,
        is_automatic: automatic,
    }
}

#[tokio::test]
async fn extracted_path_fills_text_tracks_with_default() {
    let allow = AllowList::empty();
    let dns = FakeDns;
    let (mut extractor, _, _) = FakeExtractor::ok_with_args(vec![progressive(720)]);
    let cors = CorsProbe::new(FakeProbe {
        verdict: Verdict::Allowed,
    });
    extractor.subtitles = vec![subtitle("es", false), subtitle("en", true)];
    extractor.language = Some("en".to_owned());
    let resolved = resolve_media_source(input(
        "https://example.com/watch?v=abc123",
        &allow,
        &dns,
        &extractor,
        &cors,
    ))
    .await
    .expect("extract resolves");
    assert_eq!(resolved.text_tracks.len(), 2);
    let en = resolved
        .text_tracks
        .iter()
        .find(|t| t.language.as_deref() == Some("en"))
        .expect("en track");
    assert!(en.is_default);
    assert_eq!(
        resolved.text_tracks.iter().filter(|t| t.is_default).count(),
        1
    );
    assert!(resolved.text_tracks.iter().all(|t| t.needs_mint));
}

#[test]
fn jellyfin_emby_hls_is_shaped() {
    let shaped = shape_jellyfin_emby(
        "https://jellyfin.example/videos/1/main.m3u8?MediaSourceId=abc&api_key=k",
    );
    assert!(shaped.contains("VideoCodec=h264"));
    assert!(shaped.contains("AudioCodec=aac"));
}
