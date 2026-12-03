//! Track discovery over Jellyfin `MediaStreams` shapes: mixed
//! text and image subtitles, several audio languages, default flags, and
//! external subtitle files.

use serde_json::json;

use bakawatch_media::config::{JellyfinApiKey, JellyfinServer};
use bakawatch_media::resolve::jellyfin::tracks::{MediaAttachmentDto, MediaStreamDto};
use bakawatch_schema::room::TrackKind;

const ITEM: &str = "0123456789abcdef0123456789abcdef";
const SOURCE: &str = "srcsrcsrcsrcsrcsrcsrcsrcsrcsrcsrc";
const KEY: &str = "KEY-abc123";

fn server() -> JellyfinServer {
    JellyfinServer {
        base_url: "https://jf.example".to_owned(),
        api_key: JellyfinApiKey::new(KEY),
    }
}

fn streams(value: &serde_json::Value) -> Vec<MediaStreamDto> {
    serde_json::from_value(value.clone()).expect("MediaStreams parse")
}

fn sample() -> Vec<MediaStreamDto> {
    streams(&json!([
        {"Type": "Video", "Index": 0, "Codec": "h264"},
        {"Type": "Audio", "Index": 1, "Language": "jpn", "Title": "Japanese 5.1",
         "Codec": "aac", "IsDefault": false},
        {"Type": "Audio", "Index": 2, "Language": "eng", "DisplayTitle": "English - AAC Stereo",
         "Codec": "aac", "IsDefault": true},
        {"Type": "Audio", "Index": 3, "Language": "fre", "Codec": "ac3", "IsDefault": false},
        {"Type": "Subtitle", "Index": 3, "Language": "eng", "Title": "Full", "Codec": "subrip",
         "IsDefault": false},
        {"Type": "Subtitle", "Index": 4, "Language": "eng", "Title": "Signs (PGS)",
         "Codec": "pgssub", "IsDefault": true},
        {"Type": "Subtitle", "Index": 5, "Language": "spa", "Codec": "ass", "IsDefault": false},
        {"Type": "Subtitle", "Index": 6, "Language": "ara", "Codec": "dvdsub", "IsDefault": false},
        {"Type": "Subtitle", "Index": 7, "Language": "fre", "Title": "External", "Codec": "vtt",
         "IsExternal": true, "IsDefault": false}
    ]))
}

#[test]
fn audio_tracks_list_every_language_with_the_flagged_default_first() {
    let tracks = (server())
        .source_tracks(ITEM, SOURCE, &sample(), &[])
        .expect("tracks");
    let ids: Vec<&str> = tracks.audio.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, ["2", "1", "3"]);
    let langs: Vec<Option<&str>> = tracks.audio.iter().map(|t| t.language.as_deref()).collect();
    assert_eq!(langs, [Some("en"), Some("ja"), Some("fr")]);
    assert!(tracks.audio[0].is_default);
    assert!(tracks.audio[1..].iter().all(|t| !t.is_default));
    assert_eq!(tracks.audio[0].label, "English - AAC Stereo");
    assert_eq!(tracks.audio[1].label, "Japanese 5.1");
    assert_eq!(tracks.audio[2].label, "fre");
}

#[test]
fn each_audio_track_names_its_own_master_with_audio_stream_index() {
    let tracks = (server())
        .source_tracks(ITEM, SOURCE, &sample(), &[])
        .expect("tracks");
    let srcs: Vec<String> = tracks
        .audio
        .iter()
        .map(|t| t.src.clone().unwrap_or_default())
        .collect();
    for (src, index) in srcs.iter().zip(["2", "1", "3"]) {
        assert!(src.starts_with(&format!("https://jf.example/Videos/{ITEM}/master.m3u8?")));
        assert!(src.contains(&format!("AudioStreamIndex={index}")));
        assert!(src.contains(&format!("MediaSourceId={SOURCE}")));
        assert!(src.ends_with(&format!("ApiKey={KEY}")));
    }
}

#[test]
fn each_audio_choice_has_its_own_stable_play_session() {
    let session_of = |src: &str| {
        let url = url::Url::parse(src).expect("track url");
        url.query_pairs()
            .find(|(k, _)| k == "PlaySessionId")
            .map(|(_, v)| v.into_owned())
            .expect("PlaySessionId")
    };
    let first = (server())
        .source_tracks(ITEM, SOURCE, &sample(), &[])
        .expect("tracks");
    let again = (server())
        .source_tracks(ITEM, SOURCE, &sample(), &[])
        .expect("tracks");
    let sessions: Vec<String> = first
        .audio
        .iter()
        .map(|t| session_of(t.src.as_deref().unwrap_or_default()))
        .collect();
    let repeat: Vec<String> = again
        .audio
        .iter()
        .map(|t| session_of(t.src.as_deref().unwrap_or_default()))
        .collect();
    assert_eq!(sessions, repeat, "same choice, same session on every call");
    let mut unique = sessions.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), sessions.len(), "one session per audio index");
}

#[test]
fn text_subtitles_are_served_as_their_format_and_image_subtitles_are_unavailable() {
    let tracks = (server())
        .source_tracks(ITEM, SOURCE, &sample(), &[])
        .expect("tracks");
    assert_eq!(tracks.unavailable, ["Signs (PGS)", "ara"]);
    let srcs: Vec<&str> = tracks.text.iter().map(|t| t.src.as_str()).collect();
    assert_eq!(
        srcs,
        [
            format!(
                "https://jf.example/Videos/{ITEM}/{SOURCE}/Subtitles/3/Stream.vtt?ApiKey={KEY}"
            ),
            format!(
                "https://jf.example/Videos/{ITEM}/{SOURCE}/Subtitles/5/Stream.ass?ApiKey={KEY}"
            ),
            format!(
                "https://jf.example/Videos/{ITEM}/{SOURCE}/Subtitles/7/Stream.vtt?ApiKey={KEY}"
            ),
        ]
    );
    let types: Vec<&str> = tracks.text.iter().map(|t| t.track_type.as_str()).collect();
    assert_eq!(types, ["vtt", "ass", "vtt"]);
    assert!(tracks.text.iter().all(|t| t.needs_mint));
    assert!(tracks.text.iter().all(|t| t.kind == TrackKind::Subtitles));
}

#[test]
fn ssa_subtitles_are_served_raw_as_ssa() {
    let tracks = (server())
        .source_tracks(
            ITEM,
            SOURCE,
            &streams(&json!([
                {"Type": "Subtitle", "Index": 9, "Language": "eng", "Codec": "ssa", "IsDefault": false}
            ])),
            &[],
        )
        .expect("tracks");
    assert_eq!(tracks.text.len(), 1);
    assert_eq!(tracks.text[0].track_type, "ssa");
    assert!(tracks.text[0].src.contains("/Subtitles/9/Stream.ssa?"));
}

#[test]
fn styled_tracks_carry_the_source_fonts_and_webvtt_does_not() {
    let attachments: Vec<MediaAttachmentDto> = serde_json::from_value(json!([
        {"Index": 0, "FileName": "arial.ttf", "MimeType": "application/x-truetype-font"},
        {"Index": 1, "FileName": "cover.jpg", "MimeType": "image/jpeg"},
        {"Index": 2, "FileName": "fancy.otf", "MimeType": "application/octet-stream"},
    ]))
    .expect("attachments");
    let tracks = (server())
        .source_tracks(
            ITEM,
            SOURCE,
            &streams(&json!([
                {"Type": "Subtitle", "Index": 3, "Language": "eng", "Codec": "ass", "IsDefault": false},
                {"Type": "Subtitle", "Index": 5, "Language": "spa", "Codec": "srt", "IsDefault": false}
            ])),
            &attachments,
        )
        .expect("tracks");
    let fonts = |index: i64| {
        format!("https://jf.example/Videos/{ITEM}/{SOURCE}/Attachments/{index}?ApiKey={KEY}")
    };
    assert_eq!(tracks.text[0].track_type, "ass");
    assert_eq!(tracks.text[0].fonts, [fonts(0), fonts(2)]);
    assert_eq!(tracks.text[1].track_type, "vtt");
    assert!(tracks.text[1].fonts.is_empty());
}

#[test]
fn only_flagged_subtitles_are_default_and_labels_fall_back() {
    let tracks = (server())
        .source_tracks(ITEM, SOURCE, &sample(), &[])
        .expect("tracks");
    let defaults: Vec<bool> = tracks.text.iter().map(|t| t.is_default).collect();
    assert_eq!(defaults, [false, false, false]);
    assert_eq!(tracks.text[0].id, "en-1");
    assert_eq!(tracks.text[0].label, "Full");
    assert_eq!(tracks.text[1].label, "spa");
    assert_eq!(tracks.text[2].label, "External");
    assert_eq!(tracks.text[2].language.as_deref(), Some("fr"));
}

#[test]
fn a_flagged_text_subtitle_moves_first_and_is_the_default() {
    let value = json!([
        {"Type": "Subtitle", "Index": 2, "Language": "eng", "Codec": "srt", "IsDefault": false},
        {"Type": "Subtitle", "Index": 3, "Language": "eng", "Title": "Forced", "Codec": "srt",
         "IsDefault": true}
    ]);
    let tracks = (server())
        .source_tracks(ITEM, SOURCE, &streams(&value), &[])
        .expect("tracks");
    assert_eq!(tracks.text[0].label, "Forced");
    assert!(tracks.text[0].is_default);
    assert!(!tracks.text[1].is_default);
}

#[test]
fn audio_without_any_flag_defaults_to_the_first_stream() {
    let value = json!([
        {"Type": "Audio", "Index": 1, "Language": "eng", "Codec": "aac"},
        {"Type": "Audio", "Index": 2, "Language": "jpn", "Codec": "aac"}
    ]);
    let tracks = (server())
        .source_tracks(ITEM, SOURCE, &streams(&value), &[])
        .expect("tracks");
    assert_eq!(tracks.audio[0].id, "1");
    assert!(tracks.audio[0].is_default);
    assert!(!tracks.audio[1].is_default);
}

#[test]
fn no_streams_means_no_tracks() {
    let tracks = (server())
        .source_tracks(ITEM, SOURCE, &[], &[])
        .expect("tracks");
    assert!(tracks.audio.is_empty());
    assert!(tracks.text.is_empty());
    assert!(tracks.unavailable.is_empty());
}

#[test]
fn every_track_url_carries_the_key_and_no_other_secret() {
    let tracks = (server())
        .source_tracks(ITEM, SOURCE, &sample(), &[])
        .expect("tracks");
    let urls = tracks
        .audio
        .iter()
        .filter_map(|t| t.src.clone())
        .chain(tracks.text.iter().map(|t| t.src.clone()));
    for url in urls {
        assert_eq!(url.matches("ApiKey=").count(), 1, "{url}");
        assert!(bakawatch_media::model::carries_api_key(&url), "{url}");
    }
}

#[test]
fn tracks_sharing_a_label_get_distinct_labels() {
    let tracks = (server())
        .source_tracks(
            ITEM,
            SOURCE,
            &streams(&json!([
                {"Type": "Subtitle", "Index": 1, "Language": "eng", "Title": "full", "Codec": "srt", "IsDefault": false},
                {"Type": "Subtitle", "Index": 2, "Language": "jpn", "Title": "full", "Codec": "srt", "IsDefault": false},
                {"Type": "Subtitle", "Index": 3, "Language": "rus", "Title": "full", "Codec": "ass", "IsDefault": false}
            ])),
            &[],
        )
        .expect("tracks");
    let labels: Vec<&str> = tracks.text.iter().map(|t| t.label.as_str()).collect();
    assert_eq!(labels, ["full", "full #2", "full #3"]);
}
