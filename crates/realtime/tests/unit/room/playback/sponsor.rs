//! SponsorBlock skip rule over a fake room: grace, cancel, undo, show-only,
//! SponsorBlock off, and a segment at the end of the item.

use num_traits::ToPrimitive;

use bakawatch_realtime::room::playback::projected_ms;
use bakawatch_realtime::room::playback::sponsor::{cancel, evaluate_skip, sponsor_pending, undo};
use bakawatch_schema::room::action_detail::StoredActionLogDetail;
use bakawatch_schema::room::action_detail::{ActionLogDetail, PlaybackSkipDetail};
use bakawatch_schema::room::{
    OwnerKind, PlaylistItem, RoomState, SponsorBlockSettings, SponsorCategory, SponsorMode,
    SponsorSegment, create_room_state,
};

const NOW: i64 = 1_700_000_000_000;
const LIMIT: u32 = 500;
const DURATION_MS: i64 = 600_000;

fn segment(start_ms: u64, end_ms: u64, category: &str) -> SponsorSegment {
    SponsorSegment {
        start_ms,
        end_ms,
        category: serde_json::from_value(serde_json::Value::from(category))
            .expect("known category"),
        action_type: serde_json::from_value(serde_json::Value::from("skip")).expect("skip"),
    }
}

/// A playing room at 0 with one item of [`DURATION_MS`] and three segments:
/// a sponsor (10 s–20 s), an intro (30 s–40 s), a self-promo at the end.
fn room() -> RoomState {
    let mut state = create_room_state("room-sb", "owner-1", OwnerKind::User, NOW);
    let mut item = PlaylistItem {
        id: "item-1".to_owned(),
        ..PlaylistItem::default()
    };
    #[allow(
        clippy::cast_precision_loss,
        reason = "test durations are small whole milliseconds"
    )]
    {
        item.duration_ms = Some(DURATION_MS as f64);
    }
    item.sponsor_segments = vec![
        segment(10_000, 20_000, "sponsor"),
        segment(30_000, 40_000, "intro"),
        segment(590_000, 600_000, "selfpromo"),
    ];
    state.playlist.push(item);
    state.playback.paused = false;
    state.playback.timeline_anchor_ms = 0;
    state.playback.server_now_ms = NOW;
    state
}

/// The playhead (ms) at wall-clock `at`.
fn playhead(state: &RoomState, at: i64) -> i64 {
    projected_ms(state, at).floor().to_i64().unwrap_or(-1)
}

#[test]
fn entering_a_skip_segment_waits_for_the_grace_then_seeks_to_its_end() {
    let mut state = room();
    assert!(sponsor_pending(&state));
    // Entering the sponsor segment at 10 s records a pending skip, no seek yet.
    assert!(evaluate_skip(&mut state, NOW + 10_000, LIMIT));
    let pending = state
        .playback
        .sponsor
        .as_ref()
        .and_then(|sponsor| sponsor.pending.clone())
        .expect("pending skip");
    assert_eq!((pending.start_ms, pending.end_ms), (10_000, 20_000));
    assert_eq!(
        playhead(&state, NOW + 11_000),
        11_000,
        "no seek inside the grace"
    );
    // Still inside the grace: nothing changes.
    assert!(!evaluate_skip(&mut state, NOW + 11_000, LIMIT));
    // Grace over: one seek to the segment end, logged once.
    assert!(evaluate_skip(&mut state, NOW + 12_000, LIMIT));
    assert_eq!(playhead(&state, NOW + 12_000), 20_000);
    let sponsor = state.playback.sponsor.clone().expect("sponsor state");
    assert!(sponsor.pending.is_none());
    let last = sponsor.last_skip.expect("last skip");
    assert_eq!(
        (last.start_ms, last.end_ms, last.from_ms),
        (10_000, 20_000, 12_000)
    );
    let skips = state
        .action_log
        .iter()
        .filter(|entry| entry.action == "playback.skip")
        .count();
    assert_eq!(skips, 1);
    assert_eq!(
        state.action_log[0].detail,
        Some(StoredActionLogDetail::Known(ActionLogDetail::PlaybackSkip(
            PlaybackSkipDetail {
                category: SponsorCategory::Sponsor,
                start_ms: 10_000,
                from_ms: 12_000,
                to_ms: 20_000,
            }
        )))
    );
}

#[test]
fn paused_room_never_skips() {
    let mut state = room();
    state.playback.paused = true;
    assert!(!evaluate_skip(&mut state, NOW + 10_000, LIMIT));
    assert!(state.playback.sponsor.is_none());
}

#[test]
fn show_only_and_off_segments_never_skip() {
    let mut state = room();
    state.sponsor_block = Some(SponsorBlockSettings {
        enabled: true,
        ..SponsorBlockSettings::default()
    });
    // Intro is show-only by default: entering it does nothing.
    evaluate_skip(&mut state, NOW + 30_000, LIMIT);
    assert!(state.playback.sponsor.is_none());
    // Sponsor set to show only: no pending either.
    state
        .sponsor_block
        .as_mut()
        .expect("settings")
        .categories
        .insert("sponsor".to_owned(), SponsorMode::Show);
    evaluate_skip(&mut state, NOW + 10_000, LIMIT);
    assert!(state.playback.sponsor.is_none());
    evaluate_skip(&mut state, NOW + 15_000, LIMIT);
    assert_eq!(playhead(&state, NOW + 15_000), 15_000);
    // Sponsor set to off: still no pending, no seek.
    state
        .sponsor_block
        .as_mut()
        .expect("settings")
        .categories
        .insert("sponsor".to_owned(), SponsorMode::Off);
    evaluate_skip(&mut state, NOW + 12_000, LIMIT);
    assert!(state.playback.sponsor.is_none());
    evaluate_skip(&mut state, NOW + 18_000, LIMIT);
    assert_eq!(playhead(&state, NOW + 18_000), 18_000);
}

#[test]
fn sponsorblock_off_does_nothing() {
    let mut state = room();
    state.sponsor_block = Some(SponsorBlockSettings {
        enabled: false,
        ..SponsorBlockSettings::default()
    });
    assert!(!sponsor_pending(&state));
    evaluate_skip(&mut state, NOW + 10_000, LIMIT);
    evaluate_skip(&mut state, NOW + 13_000, LIMIT);
    assert!(state.playback.sponsor.is_none());
    assert_eq!(playhead(&state, NOW + 13_000), 13_000);
}

#[test]
fn cancel_during_grace_plays_through_that_segment() {
    let mut state = room();
    evaluate_skip(&mut state, NOW + 10_000, LIMIT);
    cancel(&mut state, "mod-1", NOW + 11_000, LIMIT);
    let sponsor = state.playback.sponsor.clone().expect("sponsor state");
    assert!(sponsor.pending.is_none());
    assert_eq!(sponsor.cancelled, vec![10_000]);
    // Past the grace and through the segment: no seek, the playhead runs on.
    assert!(!evaluate_skip(&mut state, NOW + 12_500, LIMIT));
    assert_eq!(playhead(&state, NOW + 15_000), 15_000);
    assert!(state.action_log.iter().any(|entry| {
        entry.action == "playback.skip.cancelled" && entry.actor_id.as_deref() == Some("mod-1")
    }));
}

#[test]
fn cancel_without_pending_changes_nothing() {
    let mut state = room();
    let before = state.clone();
    cancel(&mut state, "owner-1", NOW + 1_000, LIMIT);
    assert_eq!(state.playback, before.playback);
    assert!(state.action_log.is_empty());
}

#[test]
fn a_seek_back_before_a_cancelled_segment_skips_it_again() {
    let mut state = room();
    evaluate_skip(&mut state, NOW + 10_000, LIMIT);
    cancel(&mut state, "owner-1", NOW + 10_500, LIMIT);
    evaluate_skip(&mut state, NOW + 12_500, LIMIT);
    // The viewer scrubs back to 5 s: the cancellation is forgotten.
    state.playback.timeline_anchor_ms = 5_000;
    state.playback.server_now_ms = NOW + 13_000;
    evaluate_skip(&mut state, NOW + 13_000, LIMIT);
    // Nothing is held any more, so the sponsor block is dropped.
    assert!(state.playback.sponsor.is_none());
    // Playing back into the segment starts a fresh grace.
    evaluate_skip(&mut state, NOW + 18_000, LIMIT);
    assert!(
        state
            .playback
            .sponsor
            .as_ref()
            .is_some_and(|sponsor| sponsor.pending.is_some())
    );
}

#[test]
fn undo_seeks_back_to_the_segment_start_and_keeps_it_playing_through() {
    let mut state = room();
    evaluate_skip(&mut state, NOW + 10_000, LIMIT);
    evaluate_skip(&mut state, NOW + 12_000, LIMIT);
    assert_eq!(playhead(&state, NOW + 12_000), 20_000);
    undo(&mut state, "mod-1", NOW + 12_500, LIMIT);
    assert_eq!(playhead(&state, NOW + 12_500), 10_000);
    let sponsor = state.playback.sponsor.clone().expect("sponsor state");
    assert!(sponsor.last_skip.is_none());
    // The segment is not skipped again on the next evaluation.
    assert!(!evaluate_skip(&mut state, NOW + 13_000, LIMIT));
    let sponsor = state.playback.sponsor.clone().expect("sponsor state");
    assert!(sponsor.pending.is_none());
    assert_eq!(sponsor.cancelled, vec![10_000]);
    assert!(state.action_log.iter().any(|entry| {
        entry.action == "playback.skip.undone" && entry.actor_id.as_deref() == Some("mod-1")
    }));
}

#[test]
fn undo_without_a_skip_changes_nothing() {
    let mut state = room();
    let before = state.clone();
    undo(&mut state, "owner-1", NOW + 1_000, LIMIT);
    assert_eq!(state.playback, before.playback);
    assert!(state.action_log.is_empty());
}

#[test]
fn a_segment_at_the_end_seeks_to_the_duration() {
    let mut state = room();
    evaluate_skip(&mut state, NOW + 590_000, LIMIT);
    evaluate_skip(&mut state, NOW + 592_500, LIMIT);
    assert_eq!(playhead(&state, NOW + 592_500), DURATION_MS);
}

#[test]
fn per_category_modes_follow_the_room_settings() {
    let mut state = room();
    let settings = state
        .sponsor_block
        .get_or_insert_with(SponsorBlockSettings::default);
    settings
        .categories
        .insert("intro".to_owned(), SponsorMode::Skip);
    evaluate_skip(&mut state, NOW + 30_000, LIMIT);
    evaluate_skip(&mut state, NOW + 32_100, LIMIT);
    assert_eq!(playhead(&state, NOW + 32_100), 40_000);
}
