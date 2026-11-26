use bakawatch_media::resolve::captions::*;

use yt_dlp::model::caption::{Extension, Subtitle};

fn manual(lang: &str, ext: Extension) -> Subtitle {
    Subtitle {
        language_code: Some(lang.to_owned()),
        language_name: Some(format!("{lang}-name")),
        url: format!("https://timedtext.example/{lang}.{}", ext.as_str()),
        extension: ext,
        is_automatic: false,
    }
}

fn automatic(lang: &str, ext: Extension) -> Subtitle {
    Subtitle {
        language_code: Some(lang.to_owned()),
        language_name: None,
        url: format!("https://timedtext.example/auto-{lang}.{}", ext.as_str()),
        extension: ext,
        is_automatic: true,
    }
}

#[test]
fn keeps_every_track_without_a_cap() {
    let many: Vec<Subtitle> = (0..60)
        .map(|i| manual(&format!("lang{i:02}"), Extension::Vtt))
        .collect();
    let tracks = build_text_tracks(&many, None);
    assert_eq!(tracks.len(), 60);
}

#[test]
fn default_goes_to_original_language_first() {
    let tracks = build_text_tracks(
        &[manual("es", Extension::Vtt), manual("en", Extension::Vtt)],
        Some("en"),
    );
    assert_eq!(tracks.len(), 2);
    assert_eq!(tracks[0].language.as_deref(), Some("en"));
    assert!(tracks[0].is_default);
    assert!(!tracks[1].is_default);
}

#[test]
fn automatic_captions_sort_after_embedded() {
    let tracks = build_text_tracks(
        &[
            automatic("ar", Extension::Vtt),
            manual("es", Extension::Vtt),
            manual("en", Extension::Vtt),
            automatic("de", Extension::Vtt),
        ],
        Some("en"),
    );
    let langs: Vec<_> = tracks
        .iter()
        .map(|t| t.language.as_deref().unwrap_or_default())
        .collect();
    assert_eq!(langs, vec!["en", "es", "ar", "de"]);
    assert!(tracks[0].is_default);
    assert_eq!(tracks.iter().filter(|t| t.is_default).count(), 1);
    assert_eq!(tracks[2].kind, bakawatch_schema::room::TrackKind::Captions);
    assert_eq!(tracks[3].kind, bakawatch_schema::room::TrackKind::Captions);
}

#[test]
fn default_falls_back_to_first_without_original() {
    let tracks = build_text_tracks(&[manual("es", Extension::Vtt)], None);
    assert!(tracks[0].is_default);
}

#[test]
fn regional_variant_matches_original_language() {
    let tracks = build_text_tracks(&[manual("en-US", Extension::Vtt)], Some("en"));
    assert!(tracks[0].is_default);
}

#[test]
fn vtt_upgrades_non_vtt_pick_and_manual_wins_ties() {
    // First pick per language wins, except a VTT candidate replaces a
    // except a VTT candidate replaces a non-VTT pick — even an
    // automatic VTT over a manual SRT (players handle VTT natively).
    // Same-format ties keep the manual track (visited first).
    let tracks = build_text_tracks(
        &[
            automatic("en", Extension::Vtt),
            manual("en", Extension::Srt),
            manual("fr", Extension::Srt),
            manual("fr", Extension::Vtt),
            automatic("de", Extension::Srt),
            manual("de", Extension::Srt),
        ],
        None,
    );
    assert_eq!(tracks.len(), 3);
    let en = tracks
        .iter()
        .find(|t| t.language.as_deref() == Some("en"))
        .expect("en track");
    assert_eq!(en.kind, bakawatch_schema::room::TrackKind::Captions);
    assert_eq!(en.track_type, "vtt");
    let fr = tracks
        .iter()
        .find(|t| t.language.as_deref() == Some("fr"))
        .expect("fr track");
    assert_eq!(fr.kind, bakawatch_schema::room::TrackKind::Subtitles);
    assert_eq!(fr.track_type, "vtt");
    let de = tracks
        .iter()
        .find(|t| t.language.as_deref() == Some("de"))
        .expect("de track");
    assert_eq!(de.kind, bakawatch_schema::room::TrackKind::Subtitles);
    assert_eq!(de.track_type, "srt");
}

#[test]
fn kinds_and_unminted_src_are_marked() {
    let tracks = build_text_tracks(
        &[
            manual("en", Extension::Vtt),
            automatic("es", Extension::Srt),
        ],
        Some("en"),
    );
    let en = &tracks[0];
    assert_eq!(en.kind, bakawatch_schema::room::TrackKind::Subtitles);
    assert_eq!(en.track_type, "vtt");
    assert!(en.needs_mint);
    let es = tracks
        .iter()
        .find(|t| t.language.as_deref() == Some("es"))
        .expect("es track");
    assert_eq!(es.kind, bakawatch_schema::room::TrackKind::Captions);
    assert!(es.needs_mint);
}

#[test]
fn youtube_timedtext_detection() {
    assert!(is_youtube_timedtext_url(
        "https://www.youtube.com/api/timedtext?v=abc&lang=en&fmt=vtt"
    ));
    assert!(is_youtube_timedtext_url(
        "https://youtube.com/api/timedtext?v=abc&lang=en&fmt=vtt"
    ));
    assert!(is_youtube_timedtext_url(
        "https://m.youtube.com/api/timedtext?v=abc&lang=en&fmt=vtt"
    ));
    // Same host but not a caption endpoint: untouched.
    assert!(!is_youtube_timedtext_url(
        "https://www.youtube.com/watch?v=abc"
    ));
    // Non-YouTube caption hosts: untouched.
    assert!(!is_youtube_timedtext_url("https://cdn.example/en.vtt"));
    // Host lookalikes must never match.
    assert!(!is_youtube_timedtext_url(
        "https://notyoutube.com/api/timedtext?lang=en"
    ));
    assert!(!is_youtube_timedtext_url(
        "https://youtube.com.evil.example/api/timedtext?lang=en"
    ));
    // Unfetchable or unparsable input: no match.
    assert!(!is_youtube_timedtext_url(
        "ftp://www.youtube.com/api/timedtext?lang=en"
    ));
    assert!(!is_youtube_timedtext_url("not a url"));
}

#[test]
fn skips_unusable_tracks() {
    let mut bad = manual("en", Extension::Vtt);
    bad.url = "ftp://cdn.example/en.vtt".to_owned();
    let mut no_lang = manual("fr", Extension::Vtt);
    no_lang.language_code = None;
    let tracks = build_text_tracks(&[bad, no_lang], None);
    assert_eq!(tracks, [] as [bakawatch_schema::room::TextTrack; 0]);
}

#[test]
fn wire_shape_keys() {
    let tracks = build_text_tracks(&[manual("en", Extension::Vtt)], Some("en"));
    let value = serde_json::to_value(&tracks).expect("serializes");
    let track = &value[0];
    assert_eq!(track["id"], "en-1");
    assert_eq!(track["kind"], "subtitles");
    assert_eq!(track["type"], "vtt");
    assert_eq!(track["isDefault"], true);
    assert!(track.get("needs_mint").is_none());
    assert!(track.get("needsMint").is_none());
}
