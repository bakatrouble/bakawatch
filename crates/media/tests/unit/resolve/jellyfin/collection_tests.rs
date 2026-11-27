//! Series and season enumeration tests against a fake Jellyfin:
//! ordering (specials last for a series), virtual episodes, the key on the
//! Primary image only, season scoping, and the single-item fall-through.

use std::collections::HashMap;

use axum::Json;
use axum::Router;
use axum::extract::{Path, Query};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use serde_json::{Value, json};

use bakawatch_media::config::{JellyfinApiKey, JellyfinServer};
use bakawatch_media::resolve::jellyfin::collection::VIRTUAL_EPISODE_REASON;
use bakawatch_media::resolve::jellyfin::{JellyfinLink, LinkKind};

const KEY: &str = "KEY-collection-789";
const SERIES: &str = "00000000000000000000000000000100";
const SEASON_1: &str = "00000000000000000000000000000200";
const SEASON_2: &str = "00000000000000000000000000000300";
const SEASON_0: &str = "00000000000000000000000000000400";
const MOVIE: &str = "00000000000000000000000000000500";

fn id(n: u32) -> String {
    format!("{n:032x}")
}

/// One episode for the fake listing.
fn episode(
    number: u32,
    season: i64,
    index: i64,
    name: &str,
    ticks: Option<i64>,
    virtual_: bool,
) -> Value {
    let mut item = json!({
        "Id": id(number),
        "Type": "Episode",
        "Name": name,
        "SeriesId": SERIES,
        "SeriesName": "Show",
        "ParentIndexNumber": season,
        "IndexNumber": index,
        "LocationType": if virtual_ { "Virtual" } else { "FileSystem" },
        // A missing episode has no artwork on the server.
        "ImageTags": if virtual_ { json!({}) } else { json!({"Primary": "tag"}) },
    });
    if let Some(ticks) = ticks {
        item["RunTimeTicks"] = json!(ticks);
    }
    item
}

/// The listing, deliberately out of order. Season 0 is the specials season.
fn episodes() -> Vec<Value> {
    vec![
        episode(0x2000, 2, 1, "Return", Some(9_000_000_000), false),
        episode(0x4000, 0, 1, "Special", Some(6_000_000_000), false),
        episode(0x1002, 1, 3, "Missing", None, true),
        episode(0x1001, 1, 2, "Second", Some(12_000_000_000), false),
        episode(0x1000, 1, 1, "Pilot", Some(18_000_000_000), false),
    ]
}

/// `GET /Items?ids=`: the series, its seasons, and one movie.
async fn item(Query(query): Query<HashMap<String, String>>) -> Response {
    if query.get("ApiKey").map(String::as_str) != Some(KEY) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let item_id = query.get("ids").cloned().unwrap_or_default();
    let body = match item_id.as_str() {
        SERIES => json!({"Id": SERIES, "Type": "Series", "Name": "Show"}),
        SEASON_1 | SEASON_2 | SEASON_0 => {
            json!({"Id": item_id.clone(), "Type": "Season", "Name": "Season", "SeriesId": SERIES})
        }
        MOVIE => json!({"Id": MOVIE, "Type": "Movie", "Name": "Film", "RunTimeTicks": 0}),
        _ => return Json(json!({"Items": []})).into_response(),
    };
    Json(json!({"Items": [body]})).into_response()
}

/// `GET /Shows/{seriesId}/Episodes`, scoped by `SeasonId` when given.
async fn listing(
    Path(series): Path<String>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    if query.get("ApiKey").map(String::as_str) != Some(KEY) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    if series != SERIES {
        return StatusCode::NOT_FOUND.into_response();
    }
    let season = query.get("SeasonId").map(String::as_str);
    let items: Vec<Value> = episodes()
        .into_iter()
        .filter(|item| match season {
            None => true,
            Some(SEASON_1) => item["ParentIndexNumber"] == 1,
            Some(SEASON_2) => item["ParentIndexNumber"] == 2,
            Some(SEASON_0) => item["ParentIndexNumber"] == 0,
            Some(_) => false,
        })
        .collect();
    Json(json!({"Items": items, "TotalRecordCount": items.len()})).into_response()
}

/// Start the fake server on a free loopback port; returns its base URL.
async fn serve() -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    let app = Router::new()
        .route("/Items", get(item))
        .route("/Items/{id}", get(|| async { StatusCode::BAD_REQUEST }))
        .route("/Shows/{id}/Episodes", get(listing));
    tokio::spawn(async move {
        axum::serve(listener, app).await.ok();
    });
    format!("http://{addr}")
}

fn server(base: &str) -> JellyfinServer {
    JellyfinServer {
        base_url: base.to_owned(),
        api_key: JellyfinApiKey::new(KEY),
    }
}

fn link<'a>(server: &'a JellyfinServer, item_id: &str) -> JellyfinLink<'a> {
    JellyfinLink {
        server,
        item_id: item_id.to_owned(),
        kind: LinkKind::ItemPage,
    }
}

fn titles(entries: &[bakawatch_media::resolve::jellyfin::CollectionEntry]) -> Vec<&str> {
    entries.iter().map(|entry| entry.title.as_str()).collect()
}

#[tokio::test]
async fn series_lists_every_season_in_order_with_specials_last() {
    let base = serve().await;
    let server = server(&base);
    let entries = (link(&server, SERIES))
        .collection_entries()
        .await
        .expect("lists")
        .expect("a series is a collection");
    assert_eq!(
        titles(&entries),
        [
            "S01E01 – Pilot",
            "S01E02 – Second",
            "S01E03 – Missing",
            "S02E01 – Return",
            "S00E01 – Special",
        ]
    );
}

#[tokio::test]
async fn season_lists_only_its_episodes_in_plain_order() {
    let base = serve().await;
    let server = server(&base);
    let entries = (link(&server, SEASON_1))
        .collection_entries()
        .await
        .expect("lists")
        .expect("a season is a collection");
    assert_eq!(
        titles(&entries),
        ["S01E01 – Pilot", "S01E02 – Second", "S01E03 – Missing"]
    );
    // A season 0 link lists its own specials, not the series' tail.
    let specials = (link(&server, SEASON_0))
        .collection_entries()
        .await
        .expect("lists")
        .expect("a season is a collection");
    assert_eq!(titles(&specials), ["S00E01 – Special"]);
}

#[tokio::test]
async fn entries_link_to_key_free_item_pages_with_duration_and_thumbnail() {
    let base = serve().await;
    let server = server(&base);
    let entries = (link(&server, SEASON_1))
        .collection_entries()
        .await
        .expect("lists")
        .expect("collection");
    let pilot = &entries[0];
    assert_eq!(pilot.url, server.item_page_url(&id(0x1000)));
    assert_eq!(pilot.url, format!("{base}/web/#/details?id={}", id(0x1000)));
    assert!(!pilot.url.contains(KEY));
    assert_eq!(pilot.duration_secs, Some(1800.0));
    assert_eq!(pilot.unavailable, None);
    // The keyed image URL exists for minting; it is the only keyed field.
    let thumb = pilot.thumbnail_source.as_deref().expect("primary image");
    assert!(thumb.starts_with(&format!("{base}/Items/{}/Images/Primary?", id(0x1000))));
    assert!(thumb.contains(&format!("ApiKey={KEY}")));
}

#[tokio::test]
async fn virtual_episodes_stay_listed_as_unavailable() {
    let base = serve().await;
    let server = server(&base);
    let entries = (link(&server, SEASON_1))
        .collection_entries()
        .await
        .expect("lists")
        .expect("collection");
    let missing = &entries[2];
    assert_eq!(missing.unavailable.as_deref(), Some(VIRTUAL_EPISODE_REASON));
    assert_eq!(missing.duration_secs, None);
    assert!(missing.thumbnail_source.is_none());
    assert!(entries[0].unavailable.is_none());
}

#[tokio::test]
async fn a_single_item_is_not_a_collection() {
    let base = serve().await;
    let server = server(&base);
    assert_eq!(
        (link(&server, MOVIE))
            .collection_entries()
            .await
            .expect("ok"),
        None
    );
    assert!(!(link(&server, MOVIE)).is_collection().await.expect("ok"));
    assert!((link(&server, SERIES)).is_collection().await.expect("ok"));
    assert!((link(&server, SEASON_2)).is_collection().await.expect("ok"));
}

#[tokio::test]
async fn a_rejected_key_is_reported_without_the_key() {
    let base = serve().await;
    let wrong = JellyfinServer {
        base_url: base,
        api_key: JellyfinApiKey::new("wrong-key"),
    };
    let err = (link(&wrong, SERIES))
        .collection_entries()
        .await
        .expect_err("rejected");
    let text = err.to_string();
    assert!(text.contains("rejected the configured API key"), "{text}");
    assert!(!text.contains("wrong-key"));
}
