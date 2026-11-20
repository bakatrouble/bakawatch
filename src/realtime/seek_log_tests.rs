//! Seek logging: an in-progress scrub report moves the room position but writes
//! no action-log entry; a final seek is logged once.

use serde_json::json;

use super::playback::{PlaybackOp, apply_op};
use super::state::{OwnerKind, create_room_state};

fn seek_entries(state: &super::state::RoomState) -> usize {
    state
        .action_log
        .iter()
        .filter(|entry| entry.action == "playback:seek")
        .count()
}

#[test]
fn in_progress_seek_moves_the_room_without_a_log_entry() {
    let mut state = create_room_state("room-s", "owner-1", OwnerKind::User, 1_000);
    let before = state.generation;
    apply_op(
        &mut state,
        PlaybackOp::Seek,
        &json!({"targetMs": 5_000, "inProgress": true}),
        "owner-1",
        2_000,
        500,
    )
    .expect("in-progress seek applies");
    assert_eq!(state.playback.timeline_anchor_ms, 5_000, "position moves");
    assert!(state.generation > before, "room generation still bumps");
    assert_eq!(seek_entries(&state), 0, "no log entry for a scrub report");
}

#[test]
fn final_seek_is_logged_once() {
    let mut state = create_room_state("room-s", "owner-1", OwnerKind::User, 1_000);
    apply_op(
        &mut state,
        PlaybackOp::Seek,
        &json!({"targetMs": 5_000}),
        "owner-1",
        2_000,
        500,
    )
    .expect("final seek applies");
    assert_eq!(seek_entries(&state), 1, "one entry for a final seek");
    assert_eq!(state.playback.timeline_anchor_ms, 5_000);
}

#[test]
fn a_scrub_then_release_is_one_entry() {
    let mut state = create_room_state("room-s", "owner-1", OwnerKind::User, 1_000);
    for (target, t) in [(1_000, 2_000), (2_000, 2_200), (3_000, 2_400)] {
        apply_op(
            &mut state,
            PlaybackOp::Seek,
            &json!({"targetMs": target, "inProgress": true}),
            "owner-1",
            t,
            500,
        )
        .expect("scrub report applies");
    }
    apply_op(
        &mut state,
        PlaybackOp::Seek,
        &json!({"targetMs": 3_000}),
        "owner-1",
        2_600,
        500,
    )
    .expect("release applies");
    assert_eq!(seek_entries(&state), 1, "the whole scrub is one entry");
    assert_eq!(state.playback.timeline_anchor_ms, 3_000);
}
