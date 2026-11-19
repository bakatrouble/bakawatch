//! Timeline regression tests (SYNC-143): the room projection never passes
//! the current item's known duration, and changing the playing item
//! restarts the timeline at 0 while keeping the paused flag.

use std::collections::HashMap;

use serde_json::json;

use super::playback::{PlaybackOp, apply_pause, projected_ms};
use super::playlist_cmd::{PlaylistCtx, remove, reorder, select};
use super::state::{OwnerKind, PlaylistItem, create_room_state};

/// Kept here (instead of `playback.rs`) to hold that file under the line
/// cap: the six C2S playback commands round-trip through their wire names.
#[test]
fn op_message_types_round_trip() {
    assert_eq!(PlaybackOp::ALL.len(), 6);
    for op in PlaybackOp::ALL {
        assert_eq!(PlaybackOp::from_message_type(op.message_type()), Some(op));
    }
    assert_eq!(PlaybackOp::from_message_type("playlist:select"), None);
}

const NOW: i64 = 1_700_000_000_000;

fn ctx() -> PlaylistCtx<'static> {
    PlaylistCtx {
        actor_id: Some("owner-1"),
        now_ms: NOW,
        playlist_limit: 50,
        action_log_limit: 500,
    }
}

fn item(id: &str, duration_secs: Option<f64>) -> PlaylistItem {
    let mut extra = HashMap::new();
    if let Some(secs) = duration_secs {
        extra.insert("durationSeconds".to_owned(), json!(secs));
    }
    PlaylistItem {
        id: id.to_owned(),
        name: id.to_owned(),
        source_kind: "remote_url".to_owned(),
        playback_mode: "direct".to_owned(),
        source_url: "https://cdn.example/v.mp4".to_owned(),
        playable_url: "https://cdn.example/v.mp4".to_owned(),
        ingest_status: "ready".to_owned(),
        extra,
    }
}

/// Unpaused room on a 10 s item: after 600 s of wall clock the projection
/// sits at the item end, and pausing anchors the room state there too.
#[test]
fn projection_clamped_at_known_duration() {
    let mut state = create_room_state("room-1", "owner-1", OwnerKind::User, NOW - 600_000);
    state.playlist.push(item("item-1", Some(10.0)));
    state.playback.paused = false;
    state.playback.timeline_anchor_ms = 0;
    state.playback.server_now_ms = NOW - 600_000;

    assert_eq!(projected_ms(&state, NOW), 10_000.0);

    apply_pause(&mut state, None, "owner-1", NOW, 500);
    assert!(state.playback.paused);
    assert_eq!(state.playback.timeline_anchor_ms, 10_000);
}

/// No duration on the item: the projection keeps advancing, exactly as
/// before the clamp.
#[test]
fn projection_uncapped_without_duration() {
    let mut state = create_room_state("room-1", "owner-1", OwnerKind::User, NOW - 600_000);
    state.playlist.push(item("item-1", None));
    state.playback.paused = false;
    state.playback.timeline_anchor_ms = 0;
    state.playback.server_now_ms = NOW - 600_000;

    assert_eq!(projected_ms(&state, NOW), 600_000.0);

    apply_pause(&mut state, None, "owner-1", NOW, 500);
    assert_eq!(state.playback.timeline_anchor_ms, 600_000);
}

/// Selecting another item restarts the timeline at 0, keeps the paused
/// flag, advances the clock, and bumps the revision like other mutations.
#[test]
fn select_resets_timeline_and_keeps_paused_flag() {
    let mut state = create_room_state("room-1", "owner-1", OwnerKind::User, NOW - 600_000);
    state.playlist.push(item("item-1", Some(10.0)));
    state.playlist.push(item("item-2", Some(20.0)));
    state.playback.paused = false;
    state.playback.timeline_anchor_ms = 580_000;
    state.playback.server_now_ms = NOW - 600_000;
    let before = state.structural_revision;

    select(&mut state, 1, &ctx()).expect("select in range");

    assert_eq!(state.current_index, 1);
    assert_eq!(state.playback.timeline_anchor_ms, 0);
    assert_eq!(state.playback.server_now_ms, NOW);
    assert!(!state.playback.paused);
    assert_eq!(state.structural_revision, before + 1);
}

/// Re-selecting the current item restarts it from 0 as well.
#[test]
fn select_same_index_restarts_timeline() {
    let mut state = create_room_state("room-1", "owner-1", OwnerKind::User, NOW);
    state.playlist.push(item("item-1", Some(10.0)));
    state.playback.paused = true;
    state.playback.timeline_anchor_ms = 9_000;

    select(&mut state, 0, &ctx()).expect("select in range");

    assert_eq!(state.current_index, 0);
    assert_eq!(state.playback.timeline_anchor_ms, 0);
    assert!(state.playback.paused);
}

/// Removing the playing item hands playback to the next item from 0.
#[test]
fn remove_current_item_resets_timeline() {
    let mut state = create_room_state("room-1", "owner-1", OwnerKind::User, NOW - 1_000);
    state.playlist.push(item("item-1", Some(10.0)));
    state.playlist.push(item("item-2", Some(20.0)));
    state.current_index = 0;
    state.playback.paused = false;
    state.playback.timeline_anchor_ms = 5_000;

    remove(&mut state, "item-1", &ctx()).expect("remove current");

    assert_eq!(state.playlist.len(), 1);
    assert_eq!(state.playlist[0].id, "item-2");
    assert_eq!(state.current_index, 0);
    assert_eq!(state.playback.timeline_anchor_ms, 0);
    assert_eq!(state.playback.server_now_ms, NOW);
}

/// Removing any other item leaves the playing item and its timeline alone.
#[test]
fn remove_other_item_keeps_timeline() {
    let mut state = create_room_state("room-1", "owner-1", OwnerKind::User, NOW);
    state.playlist.push(item("item-1", Some(10.0)));
    state.playlist.push(item("item-2", Some(20.0)));
    state.current_index = 1;
    state.playback.paused = false;
    state.playback.timeline_anchor_ms = 12_345;
    state.playback.server_now_ms = NOW - 1_000;

    remove(&mut state, "item-1", &ctx()).expect("remove other");

    assert_eq!(state.playlist.len(), 1);
    assert_eq!(state.playlist[0].id, "item-2");
    assert_eq!(state.current_index, 0);
    assert_eq!(state.playback.timeline_anchor_ms, 12_345);
    assert_eq!(state.playback.server_now_ms, NOW - 1_000);
}

/// Reordering tracks the playing item by id, so the timeline continues.
#[test]
fn reorder_keeps_timeline() {
    let mut state = create_room_state("room-1", "owner-1", OwnerKind::User, NOW);
    state.playlist.push(item("item-1", Some(10.0)));
    state.playlist.push(item("item-2", Some(20.0)));
    state.current_index = 0;
    state.playback.timeline_anchor_ms = 7_000;

    reorder(&mut state, 0, 1, &ctx()).expect("reorder");

    assert_eq!(state.playlist[1].id, "item-1");
    assert_eq!(state.current_index, 1);
    assert_eq!(state.playback.timeline_anchor_ms, 7_000);
}
