//! Buffering wait: the room holds for a stalled moderator or owner, resumes
//! when they recover, drops a stall at the cap, and yields to user intent.

use bakawatch_schema::instant::from_unix_millis;
use serde_json::{Value, json};

use bakawatch_schema::room::rules::playback::wait::{WAIT_CAP_MS, WAIT_THRESHOLD_MS};
use bakawatch_schema::room::{
    OwnerKind, Participant, PlaylistItem, Role, RoomState, create_room_state,
};
use bakawatch_schema::shared::ParticipantUpdateMessage;

const NOW: i64 = 1_700_000_000_000;
const LIMIT: u32 = 500;

/// A playing room (not paused) with an owner, a moderator, and a guest.
fn playing_room() -> RoomState {
    let mut state = create_room_state("room-1", "owner", OwnerKind::User, NOW);
    state.add_participant(
        "owner",
        Participant::new(Role::Owner, from_unix_millis(NOW)),
        NOW,
    );
    state.add_participant(
        "mod",
        Participant::new(Role::Moderator, from_unix_millis(NOW)),
        NOW,
    );
    state.add_participant(
        "guest",
        Participant::new(Role::Guest, from_unix_millis(NOW)),
        NOW,
    );
    state.playlist.push(PlaylistItem {
        id: "item-1".to_owned(),
        ..Default::default()
    });
    state.playback.paused = false;
    state.playback.server_now_ms = NOW;
    state.playback.timeline_anchor_ms = 10_000;
    state
}

/// Mark `uid` as loading since `since` (ms), as the presence heartbeat would.
fn stall(state: &mut RoomState, uid: &str, since: i64) {
    let participant = state.participants.get_mut(uid).expect("participant");
    participant.presence.loading = true;
    participant.presence.loading_since_ms = since;
}

fn recover(state: &mut RoomState, uid: &str) {
    let participant = state.participants.get_mut(uid).expect("participant");
    participant.presence.loading = false;
    participant.presence.loading_since_ms = 0;
}

fn actions(state: &RoomState) -> Vec<String> {
    state
        .action_log
        .iter()
        .map(|entry| entry.action.clone())
        .collect()
}

#[test]
fn guest_stall_never_pauses_the_room() {
    let mut state = playing_room();
    stall(&mut state, "guest", NOW - 5_000);
    assert!(!state.wait_pending());
    assert!(!state.evaluate_wait(NOW, LIMIT));
    assert!(state.playback.wait.is_none());
    assert!(!state.playback.paused);
}

#[test]
fn stall_shorter_than_threshold_does_not_wait() {
    let mut state = playing_room();
    stall(&mut state, "mod", NOW - WAIT_THRESHOLD_MS + 1);
    assert!(
        state.wait_pending(),
        "the ticker must keep watching this stall"
    );
    assert!(!state.evaluate_wait(NOW, LIMIT));
    assert!(state.playback.wait.is_none());
}

#[test]
fn moderator_stall_past_threshold_pauses_the_room_for_everyone() {
    let mut state = playing_room();
    stall(&mut state, "mod", NOW - 1_000);
    assert!(state.evaluate_wait(NOW, LIMIT));
    let wait = state.playback.wait.clone().expect("wait started");
    assert_eq!(wait.viewers, vec!["mod".to_owned()]);
    assert_eq!(wait.since_ms, NOW);
    assert!(state.playback.paused, "the room pauses while waiting");
    assert_eq!(actions(&state), vec!["playback:wait:start".to_owned()]);
}

#[test]
fn owner_stall_counts_like_a_moderator() {
    let mut state = playing_room();
    stall(&mut state, "owner", NOW - 1_000);
    assert!(state.evaluate_wait(NOW, LIMIT));
    assert_eq!(
        state.playback.wait.expect("wait").viewers,
        vec!["owner".to_owned()]
    );
}

#[test]
fn paused_room_does_not_start_a_wait() {
    let mut state = playing_room();
    state.playback.paused = true;
    stall(&mut state, "mod", NOW - 1_000);
    assert!(!state.evaluate_wait(NOW, LIMIT));
    assert!(state.playback.wait.is_none());
}

#[test]
fn several_stalled_viewers_are_listed_sorted() {
    let mut state = playing_room();
    stall(&mut state, "owner", NOW - 1_000);
    stall(&mut state, "mod", NOW - 1_000);
    assert!(state.evaluate_wait(NOW, LIMIT));
    assert_eq!(
        state.playback.wait.expect("wait").viewers,
        vec!["mod".to_owned(), "owner".to_owned()]
    );
}

#[test]
fn recovery_resumes_playback_from_the_frozen_position() {
    let mut state = playing_room();
    stall(&mut state, "mod", NOW - 1_000);
    state.evaluate_wait(NOW, LIMIT);
    let frozen = state.playback.timeline_anchor_ms;
    recover(&mut state, "mod");
    assert!(state.evaluate_wait(NOW + 2_000, LIMIT));
    assert!(state.playback.wait.is_none());
    assert!(!state.playback.paused, "playback resumes");
    assert_eq!(state.playback.timeline_anchor_ms, frozen);
    assert_eq!(state.playback.server_now_ms, NOW + 2_000);
    assert!(state.playback.stall_notice.is_none());
    assert_eq!(
        actions(&state),
        vec![
            "playback:wait:start".to_owned(),
            "playback:wait:end".to_owned()
        ]
    );
}

#[test]
fn stall_at_the_cap_is_dropped_and_named_in_the_notice() {
    let mut state = playing_room();
    stall(&mut state, "mod", NOW - 1_000);
    state.evaluate_wait(NOW, LIMIT);
    let at = NOW - 1_000 + WAIT_CAP_MS;
    assert!(state.evaluate_wait(at, LIMIT));
    assert!(state.playback.wait.is_none(), "no one is held any more");
    assert!(!state.playback.paused);
    let notice = state.playback.stall_notice.clone().expect("notice");
    assert_eq!(notice.user_ids, vec!["mod".to_owned()]);
    assert_eq!(notice.at_ms, at);
}

#[test]
fn capped_stall_does_not_restart_the_wait() {
    let mut state = playing_room();
    stall(&mut state, "mod", NOW - 1_000);
    state.evaluate_wait(NOW, LIMIT);
    state.evaluate_wait(NOW - 1_000 + WAIT_CAP_MS, LIMIT);
    assert!(!state.evaluate_wait(NOW - 1_000 + WAIT_CAP_MS + 250, LIMIT));
    assert!(state.playback.wait.is_none());
}

#[test]
fn one_capped_viewer_keeps_the_wait_for_the_rest() {
    let mut state = playing_room();
    stall(&mut state, "mod", NOW - 1_000);
    stall(&mut state, "owner", NOW - 20_000);
    state.evaluate_wait(NOW, LIMIT);
    let at = NOW + 10_000;
    assert!(state.evaluate_wait(at, LIMIT));
    let wait = state.playback.wait.clone().expect("still waiting");
    assert_eq!(wait.viewers, vec!["mod".to_owned()]);
    assert_eq!(wait.capped, vec!["owner".to_owned()]);
    assert!(state.playback.paused);
}

#[test]
fn play_releases_the_held_stall_until_it_restarts() {
    let mut state = playing_room();
    stall(&mut state, "mod", NOW - 1_000);
    state.evaluate_wait(NOW, LIMIT);
    state.apply_play(None, "owner", NOW + 100, LIMIT);
    assert!(state.playback.wait.is_none());
    assert!(!state.playback.paused);
    assert_eq!(state.playback.waived.get("mod"), Some(&(NOW - 1_000)));
    // Still stalled from the same episode: no new wait.
    assert!(!state.evaluate_wait(NOW + 5_000, LIMIT));
    assert!(state.playback.wait.is_none());
    // A new stall episode waits again.
    recover(&mut state, "mod");
    state.evaluate_wait(NOW + 5_100, LIMIT);
    stall(&mut state, "mod", NOW + 6_000);
    assert!(state.evaluate_wait(NOW + 7_000, LIMIT));
    assert!(state.playback.paused);
    assert!(state.playback.waived.is_empty(), "stale waivers are pruned");
}

#[test]
fn pause_while_the_wait_holds_changes_nothing() {
    let mut state = playing_room();
    stall(&mut state, "mod", NOW - 1_000);
    state.evaluate_wait(NOW, LIMIT);
    let before = state.clone();
    assert!(!state.apply_pause(None, "owner", NOW + 100, LIMIT));
    assert_eq!(state, before, "a pause on a room already held is a no-op");
    assert!(state.playback.wait.is_some());
}

#[test]
fn pause_on_a_playing_room_cancels_a_leftover_wait() {
    let mut state = playing_room();
    stall(&mut state, "mod", NOW - 1_000);
    state.evaluate_wait(NOW, LIMIT);
    // A playlist advance clears the flag but not the wait; the wait is void.
    state.playback.paused = false;
    assert!(state.apply_pause(None, "owner", NOW + 100, LIMIT));
    assert!(state.playback.wait.is_none());
    assert!(state.playback.paused);
    assert!(state.playback.waived.is_empty(), "a pause does not waive");
    assert!(!state.evaluate_wait(NOW + 200, LIMIT));
}

#[test]
fn seek_during_a_wait_keeps_it() {
    let mut state = playing_room();
    stall(&mut state, "mod", NOW - 1_000);
    state.evaluate_wait(NOW, LIMIT);
    state.apply_seek_logged(42_000.0, "owner", NOW + 100, LIMIT, true);
    assert!(state.playback.wait.is_some());
    assert!(state.playback.paused);
    assert_eq!(state.playback.timeline_anchor_ms, 42_000);
}

#[test]
fn unpause_outside_the_rules_voids_the_wait() {
    let mut state = playing_room();
    stall(&mut state, "mod", NOW - 1_000);
    state.evaluate_wait(NOW, LIMIT);
    state.playback.paused = false;
    assert!(state.evaluate_wait(NOW + 100, LIMIT));
    assert!(state.playback.wait.is_none());
}

#[test]
fn heartbeat_stamps_the_start_of_a_stall_once() {
    let mut state = playing_room();
    let loading = |value: Value| -> ParticipantUpdateMessage {
        let mut envelope = value;
        envelope
            .as_object_mut()
            .expect("object")
            .insert("type".to_owned(), json!("participant:update"));
        serde_json::from_value(envelope).expect("decode")
    };
    state
        .apply_participant_update("mod", &loading(json!({ "loading": true })), NOW)
        .expect("apply");
    assert_eq!(state.participants["mod"].presence.loading_since_ms, NOW);
    state
        .apply_participant_update("mod", &loading(json!({ "loading": true })), NOW + 900)
        .expect("apply");
    assert_eq!(
        state.participants["mod"].presence.loading_since_ms, NOW,
        "a repeated report keeps the original start"
    );
    state
        .apply_participant_update("mod", &loading(json!({ "loading": false })), NOW + 950)
        .expect("apply");
    assert_eq!(state.participants["mod"].presence.loading_since_ms, 0);
}
