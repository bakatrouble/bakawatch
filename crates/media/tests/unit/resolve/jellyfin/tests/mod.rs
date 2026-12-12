//! Jellyfin link tests: classifier cases, normalization, the
//! single-item relay plan, error mapping, and the pipeline branch. A local
//! axum server stands in for Jellyfin; no live server is contacted.

use std::collections::HashMap;

use axum::Json;
use axum::Router;
use axum::extract::Query;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use serde_json::json;
use url::Url;

use bakawatch_media::config::{JellyfinApiKey, JellyfinServer};
use bakawatch_media::resolve::jellyfin::{JellyfinLink, LinkKind};

const KEY: &str = "KEY-abc123";
const EP: &str = "0123456789abcdef0123456789abcdef";
const MULTI: &str = "fedcba9876543210fedcba9876543210";
const SERIES: &str = "11111111111111111111111111111111";
const BOOK: &str = "22222222222222222222222222222222";
const MISSING: &str = "33333333333333333333333333333333";
const TRACKS: &str = "44444444444444444444444444444444";
const SONG: &str = "55555555555555555555555555555555";
const QUALITY: &str = "66666666666666666666666666666666";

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
        QUALITY => json!({
            "Id": QUALITY, "Type": "Movie", "Name": "Quality", "RunTimeTicks": 12_000_000_000i64,
            "MediaSources": [{"Id": "q1", "MediaStreams": [
                {"Type": "Video", "Index": 0, "Codec": "h264", "Height": 1080},
                {"Type": "Audio", "Index": 1, "Language": "eng", "Codec": "aac", "IsDefault": true}
            ]}],
            "Chapters": [
                {"StartPositionTicks": 0, "Name": "Intro"},
                {"StartPositionTicks": 3_000_000_000i64, "Name": "Main"},
                {"StartPositionTicks": 9_000_000_000i64, "Name": "Credits"}
            ],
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

mod classify;
mod errors;
mod item;
mod pipeline;
