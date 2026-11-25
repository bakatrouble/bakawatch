//! Jellyfin link tests (SYNC-245): classifier cases, normalization, the
//! single-item relay plan, error mapping, and the pipeline branch. A local
//! axum server stands in for Jellyfin; no live server is contacted.

use std::collections::HashMap;
use std::net::IpAddr;

use axum::Json;
use axum::Router;
use axum::extract::Query;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use serde_json::json;
use url::Url;

use super::{JellyfinLink, LinkKind, carries_server_key, classify, normalize_pasted, resolve_link};
use crate::config::{JellyfinApiKey, JellyfinServer};
use crate::model::{ResolveFailure, ResolvedMedia};
use crate::resolve::cors_probe::{CorsProbe, ProbeMethod, ProbeResponse, ProbeTransport};
use crate::resolve::{ExtractFailure, Extractor, ResolveInput, resolve_media_source};
use crate::ytdlp::VideoInfo;
use bakawatch_egress::guard::{AllowList, DnsLookup, DnsLookupError};
use bakawatch_schema::shared::PlaybackMode;

const KEY: &str = "KEY-abc123";
const EP: &str = "0123456789abcdef0123456789abcdef";
const MULTI: &str = "fedcba9876543210fedcba9876543210";
const SERIES: &str = "11111111111111111111111111111111";
const BOOK: &str = "22222222222222222222222222222222";
const MISSING: &str = "33333333333333333333333333333333";
const TRACKS: &str = "44444444444444444444444444444444";
const SONG: &str = "55555555555555555555555555555555";

fn jf(base: &str, key: &str) -> JellyfinServer {
    JellyfinServer {
        base_url: base.to_owned(),
        api_key: JellyfinApiKey::new(key),
    }
}

/// The fake Jellyfin: `GET /Items?ids=` with the `ApiKey` query check.
async fn item(Query(query): Query<HashMap<String, String>>) -> Response {
    if query.get("ApiKey").map(String::as_str) != Some(KEY) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let id = query.get("ids").cloned().unwrap_or_default();
    let body = match id.as_str() {
        EP => json!({
            "Id": EP, "Type": "Episode", "Name": "Pilot", "SeriesName": "Show",
            "ParentIndexNumber": 1, "IndexNumber": 2, "RunTimeTicks": 12_000_000_000i64,
            "MediaSources": [{"Id": EP}], "ImageTags": {"Primary": "tag"}
        }),
        MULTI => json!({
            "Id": MULTI, "Type": "Movie", "Name": "Film", "RunTimeTicks": 0,
            "MediaSources": [{"Id": "v1"}, {"Id": "v2"}], "ImageTags": {}
        }),
        TRACKS => json!({
            "Id": TRACKS, "Type": "Movie", "Name": "Tracked", "RunTimeTicks": 0,
            "MediaSources": [{"Id": "src1", "MediaStreams": [
                {"Type": "Video", "Index": 0, "Codec": "h264"},
                {"Type": "Audio", "Index": 1, "Language": "jpn", "Codec": "aac", "IsDefault": false},
                {"Type": "Audio", "Index": 2, "Language": "eng", "Codec": "aac", "IsDefault": true},
                {"Type": "Subtitle", "Index": 3, "Language": "eng", "Codec": "srt", "IsDefault": true},
                {"Type": "Subtitle", "Index": 4, "Language": "eng", "Codec": "hdmv_pgs_subtitle"}
            ]}],
            "ImageTags": {}
        }),
        SONG => json!({
            "Id": SONG, "Type": "Audio", "Name": "Track", "RunTimeTicks": 0,
            "MediaSources": [{"Id": "asrc"}], "ImageTags": {}
        }),
        SERIES => json!({"Id": SERIES, "Type": "Series", "Name": "Show"}),
        BOOK => json!({"Id": BOOK, "Type": "Book", "Name": "Novel"}),
        _ => return Json(json!({"Items": []})).into_response(),
    };
    Json(json!({"Items": [body]})).into_response()
}

/// Start the fake server on a free loopback port; returns its base URL.
async fn serve() -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    let app = Router::new()
        .route("/Items", get(item))
        .route("/Items/{id}", get(|| async { StatusCode::BAD_REQUEST }));
    tokio::spawn(async move {
        axum::serve(listener, app).await.ok();
    });
    format!("http://{addr}")
}

fn param(url: &Url, name: &str) -> Option<String> {
    url.query_pairs()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.into_owned())
}

fn link<'a>(server: &'a JellyfinServer, item_id: &str) -> JellyfinLink<'a> {
    JellyfinLink {
        server,
        item_id: item_id.to_owned(),
        kind: LinkKind::ItemPage,
    }
}

// --- classifier -----------------------------------------------------------

#[test]
fn item_page_fragment_is_classified() {
    let servers = [jf("https://jf.example", KEY)];
    let raw = format!("https://jf.example/web/#/details?id={EP}&serverId=srv1");
    let found = classify(&raw, &servers).expect("item page");
    assert_eq!(found.kind, LinkKind::ItemPage);
    assert_eq!(found.item_id, EP);
}

#[test]
fn download_and_stream_shapes_are_classified() {
    let servers = [jf("https://jf.example", KEY)];
    let download = format!("https://jf.example/Items/{EP}/Download?ApiKey={KEY}");
    assert_eq!(
        classify(&download, &servers).map(|l| l.kind),
        Some(LinkKind::Download)
    );
    let stream = format!("https://jf.example/Videos/{EP}/master.m3u8?ApiKey={KEY}");
    let found = classify(&stream, &servers).expect("stream");
    assert_eq!(found.kind, LinkKind::Stream);
    assert_eq!(found.item_id, EP);
    let main = format!("https://jf.example/Videos/{EP}/stream.mp4?Static=true");
    assert_eq!(
        classify(&main, &servers).map(|l| l.kind),
        Some(LinkKind::Stream)
    );
}

#[test]
fn base_path_prefix_is_honoured() {
    let servers = [jf("https://jf.example/jellyfin", KEY)];
    let under = format!("https://jf.example/jellyfin/web/#/details?id={EP}");
    assert!(classify(&under, &servers).is_some());
    let outside = format!("https://jf.example/web/#/details?id={EP}");
    assert!(classify(&outside, &servers).is_none());
}

#[test]
fn other_origins_and_bad_ids_are_not_jellyfin_links() {
    let servers = [jf("https://jf.example", KEY)];
    let other_host = format!("https://evil.example/Items/{EP}/Download?ApiKey={KEY}");
    assert!(classify(&other_host, &servers).is_none());
    assert!(!carries_server_key(&other_host, &servers));
    let other_port = format!("https://jf.example:8443/Items/{EP}/Download");
    assert!(classify(&other_port, &servers).is_none());
    let traversal = "https://jf.example/Items/../../Download";
    assert!(classify(traversal, &servers).is_none());
    let short_id = "https://jf.example/Items/abc/Download";
    assert!(classify(short_id, &servers).is_none());
    let non_hex = format!("https://jf.example/Items/{}/Download", "z".repeat(32));
    assert!(classify(&non_hex, &servers).is_none());
}

#[test]
fn download_link_normalizes_to_key_free_item_page() {
    let servers = [jf("https://jf.example", KEY)];
    let raw = format!("https://jf.example/Items/{EP}/Download?ApiKey={KEY}");
    let normalized = normalize_pasted(&raw, &servers).expect("supported");
    assert_eq!(
        normalized,
        format!("https://jf.example/web/#/details?id={EP}")
    );
    assert!(!normalized.contains(KEY));
}

#[test]
fn keyed_unsupported_shape_on_a_configured_server_is_refused() {
    let servers = [jf("https://jf.example", KEY)];
    let raw = format!("https://jf.example/System/Info?ApiKey={KEY}");
    assert!(carries_server_key(&raw, &servers));
    assert!(normalize_pasted(&raw, &servers).is_err());
    let lower = format!("https://jf.example/System/Info?api_key={KEY}");
    assert!(normalize_pasted(&lower, &servers).is_err());
}

#[test]
fn unrelated_urls_pass_through_unchanged() {
    let servers = [jf("https://jf.example", KEY)];
    let plain = "https://cdn.example/clip.mp4?ApiKey=not-ours";
    assert_eq!(normalize_pasted(plain, &servers).as_deref(), Ok(plain));
    assert_eq!(normalize_pasted(plain, &[]).as_deref(), Ok(plain));
}

#[test]
fn both_api_key_spellings_shape_the_playback_url() {
    for name in ["ApiKey", "api_key"] {
        let raw = format!("https://jf.example/Videos/{EP}/master.m3u8?{name}={KEY}");
        let shaped = crate::resolve::shape_jellyfin_emby(&raw);
        let url = Url::parse(&shaped).expect("url");
        assert_eq!(param(&url, "VideoCodec").as_deref(), Some("h264"), "{name}");
        assert_eq!(param(&url, "AudioCodec").as_deref(), Some("aac"), "{name}");
        assert_eq!(
            param(&url, "SegmentContainer").as_deref(),
            Some("ts"),
            "{name}"
        );
    }
}

// --- single-item resolve against the fake server --------------------------

#[tokio::test]
async fn episode_resolves_to_a_relay_plan_with_no_key_in_source_url() {
    let base = serve().await;
    let server = jf(&base, KEY);
    let media: ResolvedMedia = resolve_link(&link(&server, EP)).await.expect("resolves");
    assert_eq!(media.title, "Show S01E02 – Pilot");
    assert_eq!(media.duration_secs, Some(1200));
    assert_eq!(media.playback_mode, PlaybackMode::Relay);
    assert_eq!(media.source_url, format!("{base}/web/#/details?id={EP}"));
    assert!(!media.source_url.contains(KEY));

    let master = Url::parse(&media.playable_url).expect("master url");
    assert_eq!(master.path(), format!("/Videos/{EP}/master.m3u8"));
    assert_eq!(param(&master, "MediaSourceId").as_deref(), Some(EP));
    assert_eq!(param(&master, "VideoCodec").as_deref(), Some("h264"));
    assert_eq!(param(&master, "AudioCodec").as_deref(), Some("aac"));
    assert_eq!(param(&master, "SegmentContainer").as_deref(), Some("ts"));
    assert_eq!(param(&master, "ApiKey").as_deref(), Some(KEY));
    let session = param(&master, "PlaySessionId").expect("PlaySessionId");
    assert_session_id_shape(&session);

    assert_eq!(media.streams.len(), 1);
    assert_eq!(media.streams[0].src, media.playable_url);
    let thumb = media.thumbnail_url.expect("primary image");
    assert!(thumb.starts_with(&format!("{base}/Items/{EP}/Images/Primary?")));
    assert!(thumb.contains(&format!("ApiKey={KEY}")));
}

#[tokio::test]
async fn item_tracks_come_from_the_first_media_source() {
    let base = serve().await;
    let server = jf(&base, KEY);
    let media = resolve_link(&link(&server, TRACKS))
        .await
        .expect("resolves");
    let audio: Vec<(&str, bool)> = media
        .audio_tracks
        .iter()
        .map(|t| (t.id.as_str(), t.is_default))
        .collect();
    assert_eq!(audio, [("2", true), ("1", false)]);
    let first = media.audio_tracks[0].src.as_deref().expect("audio src");
    let url = Url::parse(first).expect("audio master");
    assert_eq!(param(&url, "AudioStreamIndex").as_deref(), Some("2"));
    assert_eq!(param(&url, "MediaSourceId").as_deref(), Some("src1"));
    assert_eq!(param(&url, "ApiKey").as_deref(), Some(KEY));

    // SYNC-283: each audio choice gets its own session; the base master
    // (default audio) gets another, and each one is stable across resolves.
    let session_of = |src: &str| {
        let url = Url::parse(src).expect("track url");
        param(&url, "PlaySessionId").expect("PlaySessionId")
    };
    let picked = session_of(first);
    let other = session_of(media.audio_tracks[1].src.as_deref().expect("second src"));
    let base = session_of(&media.playable_url);
    assert_session_id_shape(&picked);
    assert_ne!(picked, other, "different audio index, different session");
    assert_ne!(picked, base, "explicit pick differs from default audio");
    let again = resolve_link(&link(&server, TRACKS))
        .await
        .expect("resolves again");
    assert_eq!(
        session_of(again.audio_tracks[0].src.as_deref().expect("src")),
        picked,
        "same choice, same session on every resolve"
    );

    assert_eq!(media.text_tracks.len(), 1);
    let track = &media.text_tracks[0];
    assert!(track.needs_mint);
    assert!(track.is_default);
    let vtt = Url::parse(&track.src).expect("subtitle url");
    assert_eq!(
        vtt.path(),
        format!("/Videos/{TRACKS}/src1/Subtitles/3/Stream.vtt")
    );
    assert_eq!(param(&vtt, "ApiKey").as_deref(), Some(KEY));
    assert_eq!(media.unavailable_text_tracks, ["eng"]);
    assert!(!media.source_url.contains(KEY));
    assert!(!media.playable_url.is_empty());
}

#[tokio::test]
async fn multi_version_item_uses_its_first_media_source() {
    let base = serve().await;
    let server = jf(&base, KEY);
    let media = resolve_link(&link(&server, MULTI)).await.expect("resolves");
    let master = Url::parse(&media.playable_url).expect("master url");
    assert_eq!(param(&master, "MediaSourceId").as_deref(), Some("v1"));
    assert_eq!(media.duration_secs, None, "zero ticks mean no duration");
    assert!(media.thumbnail_url.is_none(), "no primary image");
}

/// A `PlaySessionId` is 32 lowercase hex characters.
fn assert_session_id_shape(session: &str) {
    assert_eq!(session.len(), 32, "{session}");
    assert!(
        session
            .chars()
            .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c)),
        "{session}"
    );
}

#[tokio::test]
async fn audio_item_master_carries_a_stable_play_session() {
    let base = serve().await;
    let server = jf(&base, KEY);
    let first = resolve_link(&link(&server, SONG)).await.expect("resolves");
    let url = Url::parse(&first.playable_url).expect("audio master");
    assert_eq!(url.path(), format!("/Audio/{SONG}/master.m3u8"));
    let session = param(&url, "PlaySessionId").expect("PlaySessionId");
    assert_session_id_shape(&session);
    let again = resolve_link(&link(&server, SONG)).await.expect("resolves");
    assert_eq!(
        param(
            &Url::parse(&again.playable_url).expect("url"),
            "PlaySessionId"
        ),
        Some(session),
        "same item and source, same session"
    );
}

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

    let missing = failure_text(resolve_link(&link(&good, MISSING)).await);
    assert!(matches!(&missing, ResolveFailure::MetadataFailed(m) if m.contains("not found")));

    let rejected = failure_text(resolve_link(&link(&wrong_key, EP)).await);
    assert!(
        matches!(&rejected, ResolveFailure::MetadataFailed(m) if m.contains("API key")),
        "{rejected:?}"
    );

    let series = failure_text(resolve_link(&link(&good, SERIES)).await);
    assert!(matches!(&series, ResolveFailure::MetadataFailed(m) if m.contains("playlist")));

    let book = failure_text(resolve_link(&link(&good, BOOK)).await);
    assert!(
        matches!(&book, ResolveFailure::MetadataFailed(m) if m == "unsupported Jellyfin item type: Book"),
        "{book:?}"
    );

    let unreachable = jf("http://127.0.0.1:1", KEY);
    let down = failure_text(resolve_link(&link(&unreachable, EP)).await);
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

// --- pipeline branch -------------------------------------------------------

struct NoDns;

impl DnsLookup for NoDns {
    fn lookup(&self, hostname: &str) -> Result<Vec<IpAddr>, DnsLookupError> {
        Err(DnsLookupError::Failed(hostname.to_owned()))
    }
}

/// Fails the test if the yt-dlp branch runs for a Jellyfin link.
struct NeverExtractor;

impl Extractor for NeverExtractor {
    fn extract(
        &self,
        _url: &str,
        _args: &[String],
    ) -> impl std::future::Future<Output = Result<VideoInfo, ExtractFailure>> + Send {
        std::future::ready(Err(ExtractFailure(
            "yt-dlp must not run for a configured Jellyfin link".to_owned(),
        )))
    }
}

struct NoProbe;

impl ProbeTransport for NoProbe {
    fn fetch(
        &self,
        _method: ProbeMethod,
        _url: &str,
    ) -> impl std::future::Future<Output = Option<ProbeResponse>> + Send {
        std::future::ready(None)
    }
}

#[tokio::test]
async fn pasted_download_link_resolves_through_the_pipeline() {
    let base = serve().await;
    let servers = [jf(&base, KEY)];
    let allow = AllowList::from_entries(&["127.0.0.1".to_owned()]).expect("allow");
    let cors = CorsProbe::new(NoProbe);
    let pasted = format!("{base}/Items/{EP}/Download?ApiKey={KEY}");
    let media = resolve_media_source(ResolveInput {
        url: &pasted,
        name: None,
        allow: &allow,
        dns: &NoDns,
        extractor: &NeverExtractor,
        cors: &cors,
        jellyfin: &servers,
    })
    .await
    .expect("resolves");
    assert_eq!(media.playback_mode, PlaybackMode::Relay);
    assert_eq!(media.source_url, format!("{base}/web/#/details?id={EP}"));
    assert!(!media.source_url.contains(KEY));
    assert!(media.playable_url.contains("/Videos/"));
}
