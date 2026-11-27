//! Seek logging: an in-progress scrub report moves the room position but writes
//! no action-log entry; a final seek is logged once.
//!
//! Seeks run through the typed path: [`decode_playback`](crate::support::decode_playback)
//! validates the flat envelope through `PlaybackSeekMessage`, [`apply_command`]
//! mutates.

use serde_json::{Value, json};

use crate::support::decode_playback;
use bakawatch_schema::room::create_room_state;
use bakawatch_schema::room::rules::playback::apply_command;
use bakawatch_schema::room::{OwnerKind, RoomState};
use bakawatch_schema::shared::PlaybackError;

fn seek_entries(state: &RoomState) -> usize {
    state
        .action_log
        .iter()
        .filter(|entry| entry.action == "playback:seek")
        .count()
}

fn run_seek(state: &mut RoomState, fields: Value, now: i64) -> Result<(), PlaybackError> {
    let mut envelope = fields;
    envelope
        .as_object_mut()
        .expect("fields object")
        .insert("type".to_owned(), Value::String("playback:seek".to_owned()));
    let cmd = decode_playback("playback:seek", &envelope)?;
    apply_command(state, &cmd, "owner-1", now, 500);
    Ok(())
}

#[test]
fn in_progress_seek_moves_the_room_without_a_log_entry() {
    let mut state = create_room_state("room-s", "owner-1", OwnerKind::User, 1_000);
    let before = state.generation;
    run_seek(
        &mut state,
        json!({"targetMs": 5_000, "inProgress": true}),
        2_000,
    )
    .expect("in-progress seek applies");
    assert_eq!(state.playback.timeline_anchor_ms, 5_000, "position moves");
    assert!(state.generation > before, "room generation still bumps");
    assert_eq!(seek_entries(&state), 0, "no log entry for a scrub report");
}

#[test]
fn final_seek_is_logged_once() {
    let mut state = create_room_state("room-s", "owner-1", OwnerKind::User, 1_000);
    run_seek(&mut state, json!({"targetMs": 5_000}), 2_000).expect("final seek applies");
    assert_eq!(seek_entries(&state), 1, "one entry for a final seek");
    assert_eq!(state.playback.timeline_anchor_ms, 5_000);
}

#[test]
fn a_scrub_then_release_is_one_entry() {
    let mut state = create_room_state("room-s", "owner-1", OwnerKind::User, 1_000);
    for (target, t) in [(1_000, 2_000), (2_000, 2_200), (3_000, 2_400)] {
        run_seek(
            &mut state,
            json!({"targetMs": target, "inProgress": true}),
            t,
        )
        .expect("scrub report applies");
    }
    run_seek(&mut state, json!({"targetMs": 3_000}), 2_600).expect("release applies");
    assert_eq!(seek_entries(&state), 1, "the whole scrub is one entry");
    assert_eq!(state.playback.timeline_anchor_ms, 3_000);
}

#[test]
fn non_boolean_in_progress_reads_as_absent() {
    // Only `inProgress: true` counts as in-progress; any other shape
    // behaves like an absent flag (a logged final seek). The typed decode
    // preserves that leniency.
    let mut state = create_room_state("room-s", "owner-1", OwnerKind::User, 1_000);
    run_seek(
        &mut state,
        json!({"targetMs": 3_000, "inProgress": "yes"}),
        2_000,
    )
    .expect("wrongly typed flag still applies");
    assert_eq!(seek_entries(&state), 1, "logged like a final seek");
}
