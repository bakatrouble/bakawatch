//! Playlist preview tests (T23): fake extractor output, fake DNS, the
//! live Valkey store, no network.
//!
//! Covers truncation at the cap, duplicates against the room playlist and
//! within the preview, unavailable entries, caller binding, the 900 s TTL,
//! and SSRF rejection.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::dbg_macro,
    clippy::todo,
    clippy::unimplemented
)]
// Test-only crate: tests fail loudly on bugs instead of threading typed
// errors everywhere (see `Cargo.toml [lints]`).

use std::net::IpAddr;

use bakasync_media::url_safety::AllowList;
use bakasync_media::url_safety::dns::{DnsLookup, DnsLookupError};
use bakasync_media::ytdlp::YtDlpError;
use bakasync_realtime::playlist_preview::{
    PREVIEW_TIMEOUT_CODE, PreviewError, PreviewRecord, RawEntry, build_preview_entries,
    caller_may_use, fetch_error_event, load_preview, new_preview_id, preview_result_event,
    save_preview, validate_preview_url,
};
use bakasync_store::test_helpers::live_valkey;

struct FakeDns;

impl DnsLookup for FakeDns {
    fn lookup(&self, hostname: &str) -> Result<Vec<IpAddr>, DnsLookupError> {
        match hostname {
            "private.test" => Ok(vec!["10.0.0.9".parse().unwrap()]),
            _ => Ok(vec!["93.184.216.34".parse().unwrap()]),
        }
    }
}

fn entry(url: &str, title: &str) -> RawEntry {
    RawEntry {
        url: url.to_owned(),
        title: title.to_owned(),
        duration_secs: Some(120.0),
        unavailable: None,
    }
}

#[tokio::test]
async fn truncation_caps_entries_and_sets_truncated() {
    let raw: Vec<RawEntry> = (0..70)
        .map(|i| entry(&format!("https://videos.test/v{i}"), &format!("Video {i}")))
        .collect();
    let (entries, truncated) = build_preview_entries(&raw, &[], 50);
    assert_eq!(entries.len(), 50);
    assert!(truncated);
    assert_eq!(entries[0].entry_id, "entry-0");
    assert_eq!(entries[49].index, 49);

    let (entries, truncated) = build_preview_entries(&raw[..50], &[], 50);
    assert_eq!(entries.len(), 50);
    assert!(!truncated, "exactly at the cap is not truncated");
}

#[tokio::test]
async fn duplicates_flagged_against_room_playlist_and_within_preview() {
    let raw = vec![
        entry("https://videos.test/v1", "One"),
        entry("https://videos.test/v2", "Two"),
        entry("https://videos.test/v2", "Two again"),
        entry("https://videos.test/v3", "Three"),
    ];
    let existing = vec!["https://videos.test/v1".to_owned()];
    let (entries, truncated) = build_preview_entries(&raw, &existing, 50);
    assert!(!truncated);
    assert!(entries[0].duplicate, "already in the room playlist");
    assert!(!entries[1].duplicate, "first preview occurrence wins");
    assert!(entries[2].duplicate, "repeated inside the preview");
    assert!(!entries[3].duplicate);
}

#[tokio::test]
async fn unavailable_entries_carry_their_reason() {
    let raw = vec![
        RawEntry {
            url: "https://videos.test/gone".to_owned(),
            title: "gone".to_owned(),
            duration_secs: None,
            unavailable: Some("Private video".to_owned()),
        },
        entry("https://videos.test/ok", "Ok"),
    ];
    let (entries, _) = build_preview_entries(&raw, &[], 50);
    assert_eq!(entries[0].unavailable.as_deref(), Some("Private video"));
    assert!(entries[1].unavailable.is_none());
    let view = entries[0].view();
    assert_eq!(view.unavailable.as_deref(), Some("Private video"));
    assert!(entries[1].view().unavailable.is_none());
    assert!(!entries[0].view().is_live);
    assert!(entries[0].view().duration_seconds.is_none());
}

#[tokio::test]
async fn preview_round_trips_and_binds_caller_and_room() {
    let valkey = live_valkey().await;
    let store = valkey.store.clone();
    let (entries, truncated) =
        build_preview_entries(&[entry("https://videos.test/v1", "One")], &[], 50);
    let record = PreviewRecord {
        preview_id: new_preview_id(),
        room_id: "room-1".to_owned(),
        caller_id: "user-1".to_owned(),
        entries,
        truncated,
    };
    save_preview(&store, &record).await.unwrap();

    // TTL is 900 s, and the room index carries the preview id.
    let key = bakasync_store::valkey::keys::playlist_preview(&record.preview_id);
    let ttl = valkey.kv.ttl(&key).await.expect("preview key has a TTL");
    assert!((899..=900).contains(&ttl), "TTL is 900 s, got {ttl}");
    assert_eq!(
        valkey
            .kv
            .set_members(&bakasync_store::valkey::keys::playlist_room_previews(
                "room-1"
            ))
            .await,
        vec![record.preview_id.clone()]
    );

    let loaded = load_preview(&store, &record.preview_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(loaded, record);
    assert!(caller_may_use(&loaded, "room-1", "user-1"));
    assert!(
        !caller_may_use(&loaded, "room-1", "user-2"),
        "another caller is rejected"
    );
    assert!(
        !caller_may_use(&loaded, "room-9", "user-1"),
        "another room is rejected"
    );

    // Result event shape: previewId + entries[], no stored URLs.
    let event = preview_result_event(&loaded);
    assert_eq!(event["type"], "playlist:preview:result");
    assert_eq!(event["previewId"], loaded.preview_id);
    assert_eq!(event["entries"].as_array().unwrap().len(), 1);
    assert!(event["entries"][0].get("url").is_none());
}

#[tokio::test]
async fn preview_ids_are_random_urlsafe() {
    let a = new_preview_id();
    let b = new_preview_id();
    assert_ne!(a, b);
    assert_eq!(a.len(), 22, "16 bytes unpadded base64url");
    assert!(
        a.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    );
}

#[tokio::test]
async fn invalid_url_gives_invalid_payload() {
    let allow = AllowList::empty();
    for bad in ["", "   ", "not a url", "ftp://videos.test/x"] {
        assert_eq!(
            validate_preview_url(bad, &FakeDns, &allow),
            Err(PreviewError::InvalidPayload),
            "{bad:?}"
        );
    }
}

#[tokio::test]
async fn ssrf_rejection_carries_the_reason() {
    let allow = AllowList::empty();
    // Literal private IP: blocked before DNS.
    let err = validate_preview_url("http://10.1.2.3/x", &FakeDns, &allow).unwrap_err();
    let event = err.event();
    assert_eq!(event["payload"]["code"], "ssrf_blocked");
    assert!(
        event["payload"]["reason"]
            .as_str()
            .unwrap()
            .contains("10.1.2.3")
    );

    // Hostname resolving to private space: blocked at re-resolution.
    let err = validate_preview_url("https://private.test/list", &FakeDns, &allow).unwrap_err();
    assert!(matches!(err, PreviewError::Ssrf(_)));
    assert!(err.event()["payload"]["reason"].is_string());

    // Public host passes.
    assert!(validate_preview_url("https://videos.test/list", &FakeDns, &allow).is_ok());
}

#[tokio::test]
async fn enumeration_timeout_maps_to_timeout_reason() {
    let event = fetch_error_event(&YtDlpError::Timeout { timeout_ms: 30_000 });
    assert_eq!(event["type"], "room:error");
    assert_eq!(event["payload"]["code"], PREVIEW_TIMEOUT_CODE);
    assert!(event["payload"]["reason"].is_string());

    let event = fetch_error_event(&YtDlpError::Extract("nope".to_owned()));
    assert_eq!(event["payload"]["code"], "resolve_failed");
    assert!(
        event["payload"]["reason"]
            .as_str()
            .unwrap()
            .contains("nope")
    );
}
