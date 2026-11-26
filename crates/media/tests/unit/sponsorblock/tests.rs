//! SponsorBlock parsing, URL building, and the fetch over a fake transport.

use std::sync::Mutex;

use bakawatch_schema::room::SponsorSegment;
use serde_json::json;

use bakawatch_media::sponsorblock::{
    SegmentTransport, fetch_segments, parse_segments, request_url, youtube_video_id,
};

#[test]
fn video_ids_come_from_every_youtube_shape() {
    let id = "dQw4w9WgXcQ";
    for url in [
        format!("https://www.youtube.com/watch?v={id}&t=10s"),
        format!("https://youtu.be/{id}?si=abc"),
        format!("https://m.youtube.com/watch?v={id}"),
        format!("https://www.youtube.com/shorts/{id}"),
        format!("https://www.youtube.com/embed/{id}"),
        format!("https://www.youtube.com/live/{id}"),
    ] {
        assert_eq!(youtube_video_id(&url).as_deref(), Some(id), "{url}");
    }
}

#[test]
fn non_youtube_and_malformed_ids_have_no_video_id() {
    for url in [
        "https://vimeo.com/123456789",
        "https://www.youtube.com/channel/UC123",
        "https://www.youtube.com/watch?v=short",
        "https://www.youtube.com/watch",
        "https://youtu.be/",
        "not a url",
    ] {
        assert_eq!(youtube_video_id(url), None, "{url}");
    }
}

fn seg(start: u64, end: u64, category: &str) -> SponsorSegment {
    SponsorSegment {
        start_ms: start,
        end_ms: end,
        category: serde_json::from_value(serde_json::Value::from(category))
            .expect("known category"),
        action_type: serde_json::from_value(serde_json::Value::from("skip")).expect("skip"),
    }
}

#[test]
fn parse_keeps_skip_segments_in_known_categories_sorted() {
    let body = json!([
        {"segment": [60.0, 70.5], "category": "selfpromo", "actionType": "skip", "UUID": "a"},
        {"segment": [10.2, 20.0], "category": "sponsor", "actionType": "skip", "votes": 3},
        {"segment": [5.0, 6.0], "category": "music_offtopic", "actionType": "mute"},
        {"segment": [5.0, 6.0], "category": "poi_highlight", "actionType": "skip"},
        {"segment": [-1.0, 6.0], "category": "intro", "actionType": "skip"},
        {"segment": [9.0, 8.0], "category": "intro", "actionType": "skip"},
        {"segment": "nope", "category": "intro", "actionType": "skip"}
    ]);
    let parsed = parse_segments(&body.to_string(), None);
    assert_eq!(
        parsed,
        vec![
            seg(10_200, 20_000, "sponsor"),
            seg(60_000, 70_500, "selfpromo")
        ]
    );
}

#[test]
fn parse_clamps_to_the_duration_and_drops_spans_past_it() {
    let body = json!([
        {"segment": [10.0, 50.0], "category": "outro", "actionType": "skip"},
        {"segment": [70.0, 80.0], "category": "outro", "actionType": "skip"}
    ]);
    let parsed = parse_segments(&body.to_string(), Some(60_000));
    assert_eq!(parsed, vec![seg(10_000, 50_000, "outro")]);
}

#[test]
fn parse_reads_a_non_array_body_as_no_segments() {
    assert!(parse_segments("{\"error\":\"not found\"}", None).is_empty());
    assert!(parse_segments("<html>", None).is_empty());
}

#[test]
fn parse_caps_the_segment_count() {
    let entries: Vec<_> = (0..150)
        .map(|i| json!({"segment": [f64::from(i) * 2.0, f64::from(i) * 2.0 + 1.0], "category": "filler", "actionType": "skip"}))
        .collect();
    let parsed = parse_segments(&serde_json::Value::Array(entries).to_string(), None);
    assert_eq!(parsed.len(), bakawatch_media::sponsorblock::MAX_SEGMENTS);
    assert_eq!(parsed[0].start_ms, 0);
}

#[test]
fn request_url_names_the_video_categories_and_action() {
    let url = request_url("https://sponsor.example/prefix", "dQw4w9WgXcQ").expect("url");
    assert!(
        url.starts_with("https://sponsor.example/prefix/api/skipSegments?"),
        "{url}"
    );
    assert!(url.contains("videoID=dQw4w9WgXcQ"), "{url}");
    assert!(url.contains("actionType=skip"), "{url}");
    assert!(url.contains("categories=%5B%22sponsor%22"), "{url}");
    assert_eq!(request_url("not a url", "dQw4w9WgXcQ"), None);
}

/// Scripted transport: returns the body and records the URL it was asked for.
struct Scripted {
    body: Option<String>,
    asked: Mutex<Vec<String>>,
}

impl SegmentTransport for Scripted {
    fn get(&self, url: &str) -> impl std::future::Future<Output = Option<String>> + Send {
        self.asked.lock().expect("lock").push(url.to_owned());
        std::future::ready(self.body.clone())
    }
}

#[tokio::test]
async fn fetch_parses_the_body_it_is_given() {
    let transport = Scripted {
        body: Some(
            json!([{"segment": [1.0, 2.0], "category": "intro", "actionType": "skip"}]).to_string(),
        ),
        asked: Mutex::new(Vec::new()),
    };
    let parsed = fetch_segments(&transport, "https://sponsor.example", "dQw4w9WgXcQ", None).await;
    assert_eq!(parsed, vec![seg(1_000, 2_000, "intro")]);
    let asked = transport.asked.lock().expect("lock");
    assert_eq!(asked.len(), 1);
    assert!(asked[0].contains("videoID=dQw4w9WgXcQ"));
}

#[tokio::test]
async fn fetch_failure_leaves_the_item_without_segments() {
    let transport = Scripted {
        body: None,
        asked: Mutex::new(Vec::new()),
    };
    let parsed = fetch_segments(&transport, "https://sponsor.example", "dQw4w9WgXcQ", None).await;
    assert!(parsed.is_empty());
}

#[tokio::test]
async fn an_empty_base_fetches_nothing() {
    let transport = Scripted {
        body: Some(json!([{"segment": [1.0, 2.0], "category": "intro"}]).to_string()),
        asked: Mutex::new(Vec::new()),
    };
    let parsed = fetch_segments(&transport, "", "dQw4w9WgXcQ", None).await;
    assert!(parsed.is_empty());
    assert!(transport.asked.lock().expect("lock").is_empty());
}
