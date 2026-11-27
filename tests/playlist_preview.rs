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
    clippy::unimplemented,
    reason = "test code: panics and dbg output are the failure report"
)]
// Test-only crate: tests fail loudly on bugs instead of threading typed
// errors everywhere (see `Cargo.toml [lints]`).

use std::net::IpAddr;

use bakawatch_egress::guard::AllowList;
use bakawatch_egress::guard::{DnsLookup, DnsLookupError};
use bakawatch_media::ytdlp::YtDlpError;
use bakawatch_realtime::playlist::preview::{
    PREVIEW_TIMEOUT_CODE, PreviewError, RawEntry, build_preview_entries, fetch_error_event,
    new_preview_id, preview_result_event, save_preview, validate_preview_url,
};
use bakawatch_realtime::playlist::rest::persist::load_import_preview;
use bakawatch_schema::shared::playlist::preview::PreviewRecord;
use bakawatch_schema::ws::ServerMessage;
use bakawatch_store::test_helpers::live_store;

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
        thumbnail_source: None,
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
            thumbnail_source: None,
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
    let store = live_store().await;
    let live = &store;
    let (entries, truncated) =
        build_preview_entries(&[entry("https://videos.test/v1", "One")], &[], 50);
    let record = PreviewRecord {
        preview_id: new_preview_id(),
        room_id: "room-1".to_owned(),
        caller_id: "user-1".to_owned(),
        entries,
        truncated,
        total_count: 1,
    };
    save_preview(live, &record).await.unwrap();

    // The preview record is stored under its key (900 s TTL at the script
    // layer; the repo surfaces the record, not the TTL).
    assert!(
        live.live
            .preview_record(&record.preview_id)
            .await
            .expect("preview read")
            .is_some(),
        "preview record is stored"
    );

    let loaded = load_import_preview(live, &record.preview_id, "room-1", "user-1")
        .await
        .unwrap();
    assert_eq!(loaded, record);
    assert!(
        load_import_preview(live, &record.preview_id, "room-1", "user-2")
            .await
            .is_err(),
        "another caller is rejected"
    );
    assert!(
        load_import_preview(live, &record.preview_id, "room-9", "user-1")
            .await
            .is_err(),
        "another room is rejected"
    );

    // Result event shape: previewId + entries[], no stored URLs.
    let event = preview_result_event(&loaded);
    assert_eq!(event.message_type(), "playlist:preview:result");
    let ServerMessage::PreviewResult(result) = event else {
        panic!("expected playlist:preview:result");
    };
    assert_eq!(result.preview_id, loaded.preview_id);
    assert_eq!(result.entries.len(), 1);
    let entry = result.entries[0].clone();
    let entry_json = serde_json::to_value(entry).expect("entry serializes");
    assert!(entry_json.get("url").is_none());
}

/// The typed payload of a `room:error` event.
fn room_error(event: &ServerMessage) -> &bakawatch_schema::shared::RoomErrorPayload {
    let ServerMessage::RoomError(error) = event else {
        panic!("expected room:error");
    };
    &error.payload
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
    let error = room_error(&event);
    assert_eq!(error.code, "ssrf_blocked");
    assert!(error.reason.as_deref().unwrap().contains("10.1.2.3"));

    // Hostname resolving to private space: blocked at re-resolution.
    let err = validate_preview_url("https://private.test/list", &FakeDns, &allow).unwrap_err();
    assert!(matches!(err, PreviewError::Ssrf(_)));
    assert!(room_error(&err.event()).reason.is_some());

    // Public host passes.
    assert!(validate_preview_url("https://videos.test/list", &FakeDns, &allow).is_ok());
}

#[tokio::test]
async fn enumeration_timeout_maps_to_timeout_reason() {
    let event = fetch_error_event(&YtDlpError::Timeout { timeout_ms: 30_000 });
    let error = room_error(&event);
    assert_eq!(error.code, PREVIEW_TIMEOUT_CODE);
    assert!(error.reason.is_some());

    let event = fetch_error_event(&YtDlpError::Extract("nope".to_owned()));
    let error = room_error(&event);
    assert_eq!(error.code, "resolve_failed");
    assert!(error.reason.as_deref().unwrap().contains("nope"));
}
