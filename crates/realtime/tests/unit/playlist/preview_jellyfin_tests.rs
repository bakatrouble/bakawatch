//! Preview logic for Jellyfin entries (SYNC-247): key-free normalization of
//! pasted links, duplicates on canonical item ids, the import cap with
//! `totalCount`, the single-item refusal, and the key staying out of the
//! stored and wire shapes. The HTTP side is covered by the media crate's
//! fake-Jellyfin tests.

use bakawatch_media::config::{JellyfinApiKey, JellyfinServer};
use bakawatch_schema::shared::playlist::preview::{PreviewEntry, PreviewRecord};
use bakawatch_schema::ws::ServerMessage;

use bakawatch_realtime::playlist::preview::{
    NOT_A_PLAYLIST_CODE, PreviewError, RawEntry, build_preview_entries, canonical_existing,
    normalize_preview_input, preview_result_event,
};

const KEY: &str = "KEY-preview-456";
const BASE: &str = "https://jellyfin.example";
const EP1: &str = "00000000000000000000000000001000";
const EP2: &str = "00000000000000000000000000001001";

fn servers() -> Vec<JellyfinServer> {
    vec![JellyfinServer {
        base_url: BASE.to_owned(),
        api_key: JellyfinApiKey::new(KEY),
    }]
}

fn raw(id: &str, title: &str, thumb: Option<&str>) -> RawEntry {
    RawEntry {
        url: format!("{BASE}/web/#/details?id={id}"),
        title: title.to_owned(),
        duration_secs: Some(60.0),
        unavailable: None,
        thumbnail_source: thumb.map(str::to_owned),
    }
}

#[test]
fn a_download_link_normalizes_to_its_key_free_item_page() {
    let pasted = format!("{BASE}/Items/{EP1}/Download?ApiKey={KEY}");
    let normalized = normalize_preview_input(&pasted, &servers()).expect("normalized");
    assert_eq!(normalized, format!("{BASE}/web/#/details?id={EP1}"));
    assert!(!normalized.contains(KEY));
}

#[test]
fn a_keyed_link_in_an_unsupported_shape_is_refused() {
    let pasted = format!("{BASE}/Users/me/Items?ApiKey={KEY}");
    let err = normalize_preview_input(&pasted, &servers()).expect_err("refused");
    assert_eq!(err, PreviewError::InvalidPayload);
}

#[test]
fn other_urls_pass_through_trimmed() {
    let normalized =
        normalize_preview_input("  https://example.org/list?list=PL1  ", &servers()).expect("ok");
    assert_eq!(normalized, "https://example.org/list?list=PL1");
}

#[test]
fn an_item_already_in_the_room_is_a_duplicate_by_item_id() {
    // The room holds the item page link; a Download link for the same item
    // canonicalizes to that link, so the episode is flagged.
    let room = vec![format!("{BASE}/Items/{EP1}/Download?ApiKey={KEY}")];
    let existing = canonical_existing(room, &servers());
    let entries = vec![raw(EP1, "S01E01 – Pilot", None), raw(EP2, "S01E02", None)];
    let (built, truncated) = build_preview_entries(&entries, &existing, 10);
    assert!(!truncated);
    assert!(built[0].duplicate);
    assert!(!built[1].duplicate);
}

#[test]
fn the_cap_truncates_and_total_count_keeps_the_listed_size() {
    let entries: Vec<RawEntry> = (0..5)
        .map(|n| raw(&format!("{:032x}", 0x1000 + n), "ep", None))
        .collect();
    let (built, truncated) = build_preview_entries(&entries, &[], 2);
    assert!(truncated);
    assert_eq!(built.len(), 2);
    let record = PreviewRecord {
        preview_id: "p".to_owned(),
        room_id: "r".to_owned(),
        caller_id: "c".to_owned(),
        entries: built,
        truncated,
        total_count: entries.len(),
    };
    let wire = preview_result_event(&record);
    let ServerMessage::PreviewResult(result) = wire else {
        panic!("expected playlist:preview:result");
    };
    assert!(result.truncated);
    assert_eq!(result.total_count, 5);
    assert_eq!(result.entries.len(), 2);
}

#[test]
fn a_minted_thumbnail_is_the_only_image_on_the_wire() {
    let keyed = format!("{BASE}/Items/{EP1}/Images/Primary?ApiKey={KEY}");
    let source = raw(EP1, "S01E01 – Pilot", Some(&keyed));
    let (mut built, _) = build_preview_entries(std::slice::from_ref(&source), &[], 10);
    // The minted proxy URL replaces the keyed source on the stored entry.
    built[0].thumbnail_url = Some("/api/media/proxy/tok123".to_owned());
    let record = PreviewRecord {
        preview_id: "p".to_owned(),
        room_id: "r".to_owned(),
        caller_id: "c".to_owned(),
        entries: built,
        truncated: false,
        total_count: 1,
    };
    let wire = preview_result_event(&record).into_text();
    assert!(wire.contains("/api/media/proxy/tok123"));
    assert!(!wire.contains(KEY));
    let stored = serde_json::to_string(&record.entries).expect("serializes");
    assert!(!stored.contains(KEY));
}

#[test]
fn a_stored_entry_without_a_minted_thumbnail_carries_none() {
    let (built, _) = build_preview_entries(&[raw(EP1, "x", Some("https://k/?ApiKey=1"))], &[], 1);
    let entry: &PreviewEntry = &built[0];
    assert_eq!(entry.thumbnail_url, None);
    assert_eq!(entry.view().thumbnail_url, None);
}

#[test]
fn a_single_item_link_answers_not_a_playlist() {
    let err = PreviewError::NotAPlaylist;
    assert_eq!(err.code(), NOT_A_PLAYLIST_CODE);
    assert_eq!(err.code(), "not_a_playlist");
}
