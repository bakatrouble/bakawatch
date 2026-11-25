//! Play/pause coalescing: a command that asks for the state the room is
//! already in changes nothing; each real transition is one reanchor, one
//! generation bump and one action-log entry, whoever sends it.

use bakawatch_realtime::room::playback::{apply_pause, apply_play};
use bakawatch_realtime::room::state::add_participant;
use bakawatch_schema::room::{
    OwnerKind, Participant, PlaylistItem, Role, RoomState, create_room_state,
};

const NOW: i64 = 1_700_000_000_000;
const LIMIT: u32 = 500;

/// A playing room with one owner and one moderator, anchored at 10 s.
fn room(paused: bool) -> RoomState {
    let mut state = create_room_state("room-1", "owner", OwnerKind::User, NOW);
    add_participant(&mut state, "owner", Participant::new(Role::Owner, NOW), NOW);
    add_participant(
        &mut state,
        "mod",
        Participant::new(Role::Moderator, NOW),
        NOW,
    );
    state.playlist.push(PlaylistItem {
        id: "item-1".to_owned(),
        ..Default::default()
    });
    state.playback.paused = paused;
    state.playback.server_now_ms = NOW;
    state.playback.timeline_anchor_ms = 10_000;
    state
}

fn logged(state: &RoomState) -> Vec<String> {
    state
        .action_log
        .iter()
        .map(|entry| entry.action.clone())
        .collect()
}

#[test]
fn play_while_playing_changes_nothing() {
    let mut state = room(false);
    let before = state.clone();
    assert!(!apply_play(&mut state, None, "owner", NOW + 500, LIMIT));
    assert_eq!(state, before);
}

#[test]
fn pause_while_paused_changes_nothing() {
    let mut state = room(true);
    let before = state.clone();
    assert!(!apply_pause(&mut state, None, "owner", NOW + 500, LIMIT));
    assert_eq!(state, before);
}

#[test]
fn no_op_keeps_the_anchor_while_the_projection_runs() {
    let mut state = room(false);
    let base = state.clone();
    assert!(!apply_play(&mut state, None, "owner", NOW + 500, LIMIT));
    assert_eq!(state.playback.timeline_anchor_ms, 10_000);
    assert_eq!(state.playback.server_now_ms, NOW);
    assert_eq!(state.generation, base.generation);
    assert_eq!(state.structural_revision, base.structural_revision);
    assert!(state.action_log.is_empty());
}

#[test]
fn same_actor_repeat_is_one_entry() {
    let mut state = room(false);
    let base = state.clone();
    assert!(apply_pause(&mut state, None, "owner", NOW + 100, LIMIT));
    let after_first = state.clone();
    assert!(!apply_pause(&mut state, None, "owner", NOW + 200, LIMIT));
    assert_eq!(state, after_first);
    assert_eq!(logged(&state), vec!["playback:pause"]);
    assert_eq!(state.generation, base.generation + 1);
}

#[test]
fn play_pause_play_inside_the_window_is_one_entry_per_transition() {
    let mut state = room(false);
    let base = state.clone();
    assert!(apply_pause(&mut state, None, "owner", NOW + 100, LIMIT));
    assert!(apply_play(&mut state, None, "mod", NOW + 200, LIMIT));
    assert!(apply_pause(&mut state, None, "owner", NOW + 300, LIMIT));
    assert_eq!(
        logged(&state),
        vec!["playback:pause", "playback:unpause", "playback:pause"]
    );
    assert_eq!(state.generation, base.generation + 3);
    assert_eq!(state.structural_revision, base.structural_revision + 3);
    assert!(state.playback.paused);
}

#[test]
fn opposite_commands_from_two_actors_are_last_write_wins() {
    let mut state = room(false);
    let base = state.clone();
    assert!(apply_pause(&mut state, None, "owner", NOW + 100, LIMIT));
    assert!(!apply_pause(&mut state, None, "mod", NOW + 120, LIMIT));
    assert!(apply_play(&mut state, None, "mod", NOW + 150, LIMIT));
    assert!(!apply_play(&mut state, None, "owner", NOW + 160, LIMIT));
    assert_eq!(logged(&state), vec!["playback:pause", "playback:unpause"]);
    assert_eq!(state.generation, base.generation + 2);
    assert!(!state.playback.paused);
}
