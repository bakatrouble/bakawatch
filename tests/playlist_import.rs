//! Playlist import tests (T24): fake preview store, fake DNS, no network.
//!
//! Covers the full import, per-entry isolation (one failure does not stop
//! the others), duplicate re-checks against the live playlist and within the
//! request, the mid-import playlist limit, caller/room binding, expired
//! previews, unknown entry ids, and the lazy (no-resolver) ingest status.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::dbg_macro,
    clippy::todo,
    clippy::unimplemented
)]
// Test-only crate: tests fail loudly on bugs instead of threading typed
// errors everywhere (see `Cargo.toml [lints]`).

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Mutex;

use bakasync_media::url_safety::AllowList;
use bakasync_media::url_safety::dns::{DnsLookup, DnsLookupError};
use bakasync_ws::realtime::dispatch::snapshot::build_snapshot_value;
use bakasync_ws::realtime::playlist_cmd::PlaylistCtx;
use bakasync_ws::realtime::playlist_import::{
    AddedItem, DUPLICATE_REASON, EntryIssue, IMPORT_RESULT_TYPE, PREVIEW_NOT_FOUND_CODE,
    UNKNOWN_ENTRY_REASON, authorize_import, import_entries, import_result_event,
    invalid_payload_event, parse_import_payload_value, preview_not_found_event,
};
use bakasync_ws::realtime::playlist_preview::{
    PreviewEntry, PreviewRecord, PreviewStore, load_preview, save_preview,
};
use bakasync_ws::realtime::state::{OwnerKind, RoomState, create_room_state};

struct FakeDns;

impl DnsLookup for FakeDns {
    fn lookup(&self, hostname: &str) -> Result<Vec<IpAddr>, DnsLookupError> {
        match hostname {
            "private.test" => Ok(vec!["10.0.0.9".parse().unwrap()]),
            _ => Ok(vec!["93.184.216.34".parse().unwrap()]),
        }
    }
}

#[derive(Default)]
struct FakePreviewStore {
    values: Mutex<HashMap<String, String>>,
}

#[async_trait::async_trait]
impl PreviewStore for FakePreviewStore {
    async fn put_preview(
        &self,
        key: String,
        value: String,
        _ttl_secs: u64,
        _room_id: &str,
        _preview_id: &str,
    ) -> Result<(), String> {
        self.values.lock().unwrap().insert(key, value);
        Ok(())
    }

    async fn get_preview(&self, key: &str) -> Result<Option<String>, String> {
        Ok(self.values.lock().unwrap().get(key).cloned())
    }
}

fn entry(entry_id: &str, index: usize, url: &str) -> PreviewEntry {
    PreviewEntry {
        entry_id: entry_id.to_owned(),
        index,
        url: url.to_owned(),
        title: format!("Video {index}"),
        duration_secs: Some(120.0),
        is_live: false,
        duplicate: false,
        unavailable: None,
    }
}

fn unavailable(entry_id: &str, index: usize, url: &str, reason: &str) -> PreviewEntry {
    PreviewEntry {
        unavailable: Some(reason.to_owned()),
        ..entry(entry_id, index, url)
    }
}

fn record(entries: Vec<PreviewEntry>) -> PreviewRecord {
    PreviewRecord {
        preview_id: "preview-1".to_owned(),
        room_id: "room-1".to_owned(),
        caller_id: "user-1".to_owned(),
        entries,
        truncated: false,
    }
}

fn ctx(limit: u32) -> PlaylistCtx<'static> {
    PlaylistCtx {
        actor_id: Some("user-1"),
        now_ms: 1000,
        playlist_limit: limit,
        action_log_limit: 500,
    }
}

fn state() -> RoomState {
    create_room_state("room-1", "user-1", OwnerKind::User, 1)
}

fn allow() -> AllowList {
    AllowList::empty()
}

#[test]
fn full_import_adds_everything_resolving_with_preview_id() {
    let mut s = state();
    let c = ctx(50);
    let dns = FakeDns;
    let rec = record(vec![
        entry("entry-0", 0, "https://videos.test/v0"),
        entry("entry-1", 1, "https://videos.test/v1"),
        entry("entry-2", 2, "https://videos.test/v2"),
    ]);
    let rev0 = s.structural_revision;
    let outcome = import_entries(
        &mut s,
        &rec,
        &[
            "entry-0".to_owned(),
            "entry-1".to_owned(),
            "entry-2".to_owned(),
        ],
        &c,
        &dns,
        &allow(),
    );
    assert_eq!(outcome.skipped, [] as [EntryIssue; 0]);
    assert_eq!(outcome.failed, [] as [EntryIssue; 0]);
    assert_eq!(outcome.added.len(), 3);
    assert_eq!(s.playlist.len(), 3);
    for item in &s.playlist {
        assert_eq!(
            item.ingest_status, "resolving",
            "no resolver runs at import"
        );
        assert_eq!(
            item.extra.get("importedFromPlaylistId"),
            Some(&serde_json::Value::String("preview-1".to_owned()))
        );
    }
    assert_eq!(
        s.structural_revision,
        rev0 + 3,
        "each added item bumps the revision once"
    );
    let adds: Vec<_> = s
        .action_log
        .iter()
        .filter(|e| e.action == "playlist.add")
        .collect();
    assert_eq!(adds.len(), 3, "one log entry per added item");
    for log in adds {
        let detail = log.detail.as_ref().expect("add logs a detail");
        assert_eq!(detail["importedFromPlaylistId"], "preview-1");
    }

    let event = import_result_event(&outcome);
    assert_eq!(event["type"], IMPORT_RESULT_TYPE);
    assert_eq!(event["outcome"].as_object().unwrap().len(), 3);
    assert_eq!(event["outcome"]["added"].as_array().unwrap().len(), 3);
    assert_eq!(event["outcome"]["added"][0]["entryId"], "entry-0");
    assert!(event["outcome"]["added"][0]["itemId"].is_string());
    assert!(
        event["outcome"]["added"][0].get("url").is_none(),
        "no stored URL leaks"
    );
    assert_eq!(event["outcome"]["skipped"].as_array().unwrap().len(), 0);
    assert_eq!(event["outcome"]["failed"].as_array().unwrap().len(), 0);

    let snapshot = build_snapshot_value(&s, false);
    assert_eq!(
        snapshot["payload"]["state"]["playlist"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
}

#[test]
fn one_failing_entry_does_not_stop_the_others() {
    let mut s = state();
    let c = ctx(50);
    let dns = FakeDns;
    let rec = record(vec![
        entry("entry-0", 0, "https://videos.test/ok-0"),
        unavailable("entry-1", 1, "https://videos.test/gone", "Private video"),
        entry("entry-2", 2, "http://127.0.0.1:8096/loopback"),
        entry("entry-3", 3, "https://videos.test/ok-3"),
    ]);
    let outcome = import_entries(
        &mut s,
        &rec,
        &[
            "entry-0".to_owned(),
            "entry-1".to_owned(),
            "entry-2".to_owned(),
            "entry-3".to_owned(),
        ],
        &c,
        &dns,
        &allow(),
    );
    assert_eq!(outcome.added.len(), 2);
    assert_eq!(s.playlist.len(), 2);
    assert_eq!(outcome.skipped, [] as [EntryIssue; 0]);
    assert_eq!(outcome.failed.len(), 2);
    assert_eq!(outcome.failed[0].entry_id, "entry-1");
    assert_eq!(outcome.failed[0].reason, "Private video");
    assert_eq!(outcome.failed[1].entry_id, "entry-2");
    assert!(
        outcome.failed[1].reason.contains("127.0.0.1"),
        "SSRF rejection carries its reason, got {}",
        outcome.failed[1].reason
    );
    // The entries around the failures still imported.
    let added_ids: Vec<&str> = outcome.added.iter().map(|a| a.entry_id.as_str()).collect();
    assert_eq!(added_ids, vec!["entry-0", "entry-3"]);
}

#[test]
fn duplicate_against_live_playlist_is_skipped() {
    let mut s = state();
    let c = ctx(50);
    let dns = FakeDns;
    // The playlist grew after the preview was taken (by another import or a
    // single add): the re-check at import time must catch it.
    let rec = record(vec![
        entry("entry-0", 0, "https://videos.test/fresh"),
        entry("entry-1", 1, "https://videos.test/v1"),
    ]);
    let outcome = import_entries(&mut s, &rec, &["entry-1".to_owned()], &c, &dns, &allow());
    assert_eq!(outcome.added.len(), 1, "first import adds the item");
    // Same URL requested again (e.g. a second preview, or a repeated entry
    // id) is a duplicate of the live playlist now.
    let rec2 = record(vec![entry("entry-0", 0, "https://videos.test/v1")]);
    let outcome = import_entries(&mut s, &rec2, &["entry-0".to_owned()], &c, &dns, &allow());
    assert_eq!(outcome.added, [] as [AddedItem; 0]);
    assert_eq!(outcome.skipped.len(), 1);
    assert_eq!(outcome.skipped[0].reason, DUPLICATE_REASON);
    assert_eq!(s.playlist.len(), 1);
}

#[test]
fn repeated_entry_in_one_request_is_a_duplicate() {
    let mut s = state();
    let c = ctx(50);
    let dns = FakeDns;
    let rec = record(vec![entry("entry-0", 0, "https://videos.test/v0")]);
    let outcome = import_entries(
        &mut s,
        &rec,
        &["entry-0".to_owned(), "entry-0".to_owned()],
        &c,
        &dns,
        &allow(),
    );
    assert_eq!(outcome.added.len(), 1);
    assert_eq!(outcome.skipped.len(), 1);
    assert_eq!(outcome.skipped[0].entry_id, "entry-0");
    assert_eq!(outcome.skipped[0].reason, DUPLICATE_REASON);
}

#[test]
fn playlist_limit_mid_import_skips_the_rest() {
    let mut s = state();
    let c = ctx(2);
    let dns = FakeDns;
    let rec = record(vec![
        entry("entry-0", 0, "https://videos.test/v0"),
        entry("entry-1", 1, "https://videos.test/v1"),
        entry("entry-2", 2, "https://videos.test/v2"),
    ]);
    let outcome = import_entries(
        &mut s,
        &rec,
        &[
            "entry-0".to_owned(),
            "entry-1".to_owned(),
            "entry-2".to_owned(),
        ],
        &c,
        &dns,
        &allow(),
    );
    assert_eq!(outcome.added.len(), 2);
    assert_eq!(outcome.skipped.len(), 1);
    assert_eq!(outcome.skipped[0].entry_id, "entry-2");
    assert_eq!(outcome.skipped[0].reason, "playlist_limit");
    assert_eq!(outcome.failed, [] as [EntryIssue; 0]);
    assert_eq!(s.playlist.len(), 2);
}

#[test]
fn unknown_entry_id_is_skipped() {
    let mut s = state();
    let c = ctx(50);
    let dns = FakeDns;
    let rec = record(vec![entry("entry-0", 0, "https://videos.test/v0")]);
    let outcome = import_entries(
        &mut s,
        &rec,
        &["entry-0".to_owned(), "entry-9".to_owned()],
        &c,
        &dns,
        &allow(),
    );
    assert_eq!(outcome.added.len(), 1);
    assert_eq!(outcome.skipped.len(), 1);
    assert_eq!(outcome.skipped[0].entry_id, "entry-9");
    assert_eq!(outcome.skipped[0].reason, UNKNOWN_ENTRY_REASON);
    assert_eq!(outcome.failed, [] as [EntryIssue; 0]);
}

#[test]
fn wrong_caller_or_room_is_rejected_without_revealing_the_record() {
    let rec = record(vec![entry("entry-0", 0, "https://videos.test/v0")]);
    assert!(authorize_import(&rec, "room-1", "user-1").is_ok());
    for (room, caller) in [
        ("room-1", "user-2"),
        ("room-9", "user-1"),
        ("room-9", "user-2"),
    ] {
        let Err(event) = authorize_import(&rec, room, caller) else {
            panic!("{room}/{caller} must be rejected");
        };
        assert_eq!(event["type"], "room:error");
        assert_eq!(event["payload"]["code"], "unauthorized");
        let text = event.to_string();
        assert!(!text.contains("videos.test"), "record must not leak");
        assert!(!text.contains("preview-1"), "record must not leak");
    }
}

#[tokio::test]
async fn expired_preview_is_not_found() {
    let store = FakePreviewStore::default();
    assert!(load_preview(&store, "missing").await.unwrap().is_none());
    let event = preview_not_found_event();
    assert_eq!(event["type"], "room:error");
    assert_eq!(event["payload"]["code"], PREVIEW_NOT_FOUND_CODE);
}

#[tokio::test]
async fn saved_preview_loads_for_import() {
    let store = FakePreviewStore::default();
    let rec = record(vec![entry("entry-0", 0, "https://videos.test/v0")]);
    save_preview(&store, &rec).await.unwrap();
    let loaded = load_preview(&store, "preview-1").await.unwrap().unwrap();
    assert_eq!(loaded, rec);
    assert!(authorize_import(&loaded, "room-1", "user-1").is_ok());
}

#[test]
fn import_payload_parsing_rejects_bad_shapes() {
    let (preview_id, entry_ids) = parse_import_payload_value(
        &serde_json::json!({"type": "playlist:import", "previewId": "p1", "entryIds": ["entry-0", "entry-1"]}),
    )
    .expect("valid payload parses");
    assert_eq!(preview_id, "p1");
    assert_eq!(entry_ids, vec!["entry-0", "entry-1"]);
    // Empty entry list is a valid no-op import.
    let (_, entry_ids) = parse_import_payload_value(
        &serde_json::json!({"type": "playlist:import", "previewId": "p1", "entryIds": []}),
    )
    .expect("empty list parses");
    assert_eq!(entry_ids, [] as [String; 0]);
    for bad in [
        serde_json::json!({"type": "playlist:import"}),
        serde_json::json!({"type": "playlist:import", "previewId": "", "entryIds": []}),
        serde_json::json!({"type": "playlist:import", "previewId": "p1"}),
        serde_json::json!({"type": "playlist:import", "previewId": "p1", "entryIds": "entry-0"}),
        serde_json::json!({"type": "playlist:import", "previewId": "p1", "entryIds": ["entry-0", 7]}),
    ] {
        assert!(parse_import_payload_value(&bad).is_none(), "reject {bad}");
        assert_eq!(
            invalid_payload_event()["payload"]["code"],
            "invalid_payload"
        );
    }
}
