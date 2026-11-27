//! Timeline regression tests: the room projection never passes
//! the current item's known duration, and changing the playing item
//! restarts the timeline at 0 while keeping the paused flag.

use serde_json::json;

use bakawatch_realtime::playlist::advance::{AdvanceOutcome, advance};
use bakawatch_realtime::playlist::cmd::{
    PlaylistCmdError, PlaylistCtx, SELECT_LOCKED_CODE, remove, reorder,
};
use bakawatch_realtime::resolve::live::SyncOutcome;
use bakawatch_realtime::room::playback::{apply_pause, projected_ms};
use bakawatch_schema::room::action_detail::StoredActionLogDetail;
use bakawatch_schema::room::action_detail::{ActionLogDetail, PlaylistAdvanceDetail};
use bakawatch_schema::room::create_room_state;
use bakawatch_schema::room::{OwnerKind, PlaylistItem};
use bakawatch_schema::shared::AdvanceReason;
use bakawatch_schema::shared::PlaybackOp;

use crate::support::decode_playlist;

/// Kept here (instead of `playback.rs`) to hold that file under the line
/// cap: the C2S playback commands carry their wire names.
#[test]
fn op_message_types_are_the_playback_wire_names() {
    assert_eq!(PlaybackOp::ALL.len(), 6);
    let names: Vec<&str> = PlaybackOp::ALL.iter().map(|op| op.message_type()).collect();
    for wire in [
        "playback:play",
        "playback:pause",
        "playback:seek",
        "playback:rate",
        "sponsorblock:cancel",
        "sponsorblock:undo",
    ] {
        assert!(names.contains(&wire), "missing {wire}");
    }
    assert!(!names.contains(&"playlist:select"));
}

const NOW: i64 = 1_700_000_000_000;

/// Decode the flat envelope through the playlist `ws::schema` structs, then
/// run the pure op — the same path the transport handler takes.
#[allow(
    clippy::too_many_arguments,
    reason = "test driver mirrors the playback command fields"
)]
fn run_cmd(
    state: &mut bakawatch_schema::room::RoomState,
    msg_type: &str,
    fields: serde_json::Value,
    can_mutate: bool,
) -> Result<SyncOutcome, PlaylistCmdError> {
    let mut envelope = fields;
    envelope.as_object_mut().expect("fields object").insert(
        "type".to_owned(),
        serde_json::Value::String(msg_type.to_owned()),
    );
    let cmd = decode_playlist(msg_type, &envelope).map_err(|_| PlaylistCmdError::BadPayload)?;
    bakawatch_realtime::resolve::live::apply_sync_op(state, &cmd, &ctx(), can_mutate)
}

fn ctx() -> PlaylistCtx<'static> {
    PlaylistCtx {
        actor_id: Some("owner-1"),
        now_ms: NOW,
        playlist_limit: 50,
        action_log_limit: 500,
    }
}

fn item(id: &str, duration_secs: Option<f64>) -> PlaylistItem {
    PlaylistItem {
        sponsor_segments: Vec::new(),
        chapters: Vec::new(),
        id: id.to_owned(),
        name: id.to_owned(),
        source_kind: bakawatch_schema::room::ItemSourceKind::RemoteUrl,
        playback_mode: "direct".to_owned(),
        source_url: "https://cdn.example/v.mp4".to_owned(),
        playable_url: "https://cdn.example/v.mp4".to_owned(),
        ingest_status: "ready".to_owned(),
        duration_seconds: duration_secs,
        ..Default::default()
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

/// Advancing past the current item removes it, hands playback to the next
/// item from 0, unpauses so it plays, and bumps the revision like other
/// mutations.
#[test]
fn advance_with_next_removes_current_and_plays_next() {
    let mut state = create_room_state("room-1", "owner-1", OwnerKind::User, NOW - 600_000);
    state.playlist.push(item("item-1", Some(10.0)));
    state.playlist.push(item("item-2", Some(20.0)));
    state.playback.paused = true;
    state.playback.timeline_anchor_ms = 580_000;
    state.playback.server_now_ms = NOW - 600_000;

    let outcome = advance(&mut state, "item-1", AdvanceReason::Skip, &ctx(), true)
        .expect("advance with a next item applies");

    assert_eq!(outcome, AdvanceOutcome::Advanced { index: 0 });
    assert_eq!(state.playlist.len(), 1);
    assert_eq!(state.playlist[0].id, "item-2");
    assert_eq!(state.playback.timeline_anchor_ms, 0);
    assert_eq!(state.playback.server_now_ms, NOW);
    assert!(!state.playback.paused);
    let last = state.action_log.last().expect("advance is logged");
    assert_eq!(last.action, "playlist.advance");
    assert_eq!(
        last.detail,
        Some(StoredActionLogDetail::Known(
            ActionLogDetail::PlaylistAdvance(PlaylistAdvanceDetail {
                item_id: "item-1".to_owned(),
                reason: AdvanceReason::Skip,
            })
        ))
    );
}

/// End-of-media advances exactly like skip once the room's own projection
/// has reached the item's known duration: here the unpaused room
/// clamps the projection at the 10 s item, so even a guest report applies.
/// Permission (`skip` needs `can_mutate`, early/unknown-duration `ended`
/// needs it too) lives in the op alongside the projection check.
#[test]
fn advance_ended_behaves_like_skip() {
    let mut state = create_room_state("room-1", "owner-1", OwnerKind::User, NOW - 600_000);
    state.playlist.push(item("item-1", Some(10.0)));
    state.playlist.push(item("item-2", Some(20.0)));
    state.playback.paused = false;
    state.playback.timeline_anchor_ms = 9_000;
    state.playback.server_now_ms = NOW - 600_000;

    let outcome = advance(&mut state, "item-1", AdvanceReason::Ended, &ctx(), false)
        .expect("ended advance applies");

    assert_eq!(outcome, AdvanceOutcome::Advanced { index: 0 });
    assert_eq!(state.playlist.len(), 1);
    assert_eq!(state.playlist[0].id, "item-2");
    assert_eq!(state.playback.timeline_anchor_ms, 0);
    assert!(!state.playback.paused);
    let last = state.action_log.last().expect("advance is logged");
    assert_eq!(
        last.detail,
        Some(StoredActionLogDetail::Known(
            ActionLogDetail::PlaylistAdvance(PlaylistAdvanceDetail {
                item_id: "item-1".to_owned(),
                reason: AdvanceReason::Ended,
            })
        ))
    );
}

/// A stale item id (already advanced past, or never current) is a no-op:
/// the state, revision, and log are untouched.
#[test]
fn advance_stale_item_id_is_noop() {
    let mut state = create_room_state("room-1", "owner-1", OwnerKind::User, NOW);
    state.playlist.push(item("item-1", Some(10.0)));
    state.playlist.push(item("item-2", Some(20.0)));
    let before = state.clone();

    let outcome = advance(&mut state, "item-2", AdvanceReason::Ended, &ctx(), false)
        .expect("stale advance never errors");

    assert_eq!(outcome, AdvanceOutcome::Noop);
    assert_eq!(state, before);
}

/// A duplicate end-of-media report for the removed item is a no-op. The
/// first report applies because the paused room sits at the item end.
#[test]
fn advance_duplicate_after_apply_is_noop() {
    let mut state = create_room_state("room-1", "owner-1", OwnerKind::User, NOW);
    state.playlist.push(item("item-1", Some(10.0)));
    state.playlist.push(item("item-2", Some(20.0)));
    state.playback.paused = true;
    state.playback.timeline_anchor_ms = 10_000;
    advance(&mut state, "item-1", AdvanceReason::Ended, &ctx(), false).expect("first applies");
    let after_first = state.clone();

    let outcome = advance(&mut state, "item-1", AdvanceReason::Ended, &ctx(), false)
        .expect("duplicate never errors");

    assert_eq!(outcome, AdvanceOutcome::Noop);
    assert_eq!(state, after_first);
}

/// The last item is never removed by advance: skip on it is a no-op, and
/// so are advances on a one-item or empty playlist.
#[test]
fn advance_on_last_item_is_noop() {
    let mut state = create_room_state("room-1", "owner-1", OwnerKind::User, NOW);
    state.playlist.push(item("item-1", Some(10.0)));
    state.playlist.push(item("item-2", Some(20.0)));
    let before = state.clone();

    let outcome = advance(&mut state, "item-2", AdvanceReason::Skip, &ctx(), true)
        .expect("last-item advance never errors");

    assert_eq!(outcome, AdvanceOutcome::Noop);
    assert_eq!(state, before);

    let mut solo = create_room_state("room-1", "owner-1", OwnerKind::User, NOW);
    solo.playlist.push(item("item-1", Some(10.0)));
    let solo_before = solo.clone();
    let outcome = advance(&mut solo, "item-1", AdvanceReason::Skip, &ctx(), true)
        .expect("solo advance never errors");
    assert_eq!(outcome, AdvanceOutcome::Noop);
    assert_eq!(solo, solo_before);

    let mut empty = create_room_state("room-1", "owner-1", OwnerKind::User, NOW);
    let empty_before = empty.clone();
    let outcome = advance(&mut empty, "item-9", AdvanceReason::Ended, &ctx(), false)
        .expect("empty advance never errors");
    assert_eq!(outcome, AdvanceOutcome::Noop);
    assert_eq!(empty, empty_before);
}

/// `playlist:select` no longer switches the playing item: the wire op is
/// rejected with `selection_locked`, enforced here (both backends), not
/// only in the UI.
#[test]
fn select_is_rejected_with_selection_locked() {
    let mut state = create_room_state("room-1", "owner-1", OwnerKind::User, NOW);
    state.playlist.push(item("item-1", Some(10.0)));
    state.playlist.push(item("item-2", Some(20.0)));
    let before = state.clone();

    let Err(err) = run_cmd(&mut state, "playlist:select", json!({"index": 1}), true) else {
        panic!("select must be rejected");
    };

    assert_eq!(err, PlaylistCmdError::SelectLocked);
    assert_eq!(err.code(), SELECT_LOCKED_CODE);
    assert_eq!(state, before);
}

/// `playlist:advance` with an unknown reason is a bad payload.
#[test]
fn advance_unknown_reason_is_invalid_payload() {
    let mut state = create_room_state("room-1", "owner-1", OwnerKind::User, NOW);
    state.playlist.push(item("item-1", Some(10.0)));
    state.playlist.push(item("item-2", Some(20.0)));
    let before = state.clone();

    let Err(err) = run_cmd(
        &mut state,
        "playlist:advance",
        json!({"itemId": "item-1", "reason": "bogus"}),
        false,
    ) else {
        panic!("unknown reason must be rejected");
    };

    assert_eq!(err, PlaylistCmdError::BadPayload);
    assert_eq!(state, before);
}

/// Removing the playing item hands playback to the next item from 0.
#[test]
fn remove_current_item_resets_timeline() {
    let mut state = create_room_state("room-1", "owner-1", OwnerKind::User, NOW - 1_000);
    state.playlist.push(item("item-1", Some(10.0)));
    state.playlist.push(item("item-2", Some(20.0)));
    state.playback.paused = false;
    state.playback.timeline_anchor_ms = 5_000;

    remove(&mut state, "item-1", &ctx()).expect("remove current");

    assert_eq!(state.playlist.len(), 1);
    assert_eq!(state.playlist[0].id, "item-2");
    assert_eq!(state.playback.timeline_anchor_ms, 0);
    assert_eq!(state.playback.server_now_ms, NOW);
}

/// Removing a queued item leaves the playing (head) item and its timeline
/// alone.
#[test]
fn remove_queued_item_keeps_timeline() {
    let mut state = create_room_state("room-1", "owner-1", OwnerKind::User, NOW);
    state.playlist.push(item("item-1", Some(10.0)));
    state.playlist.push(item("item-2", Some(20.0)));
    state.playback.paused = false;
    state.playback.timeline_anchor_ms = 12_345;
    state.playback.server_now_ms = NOW - 1_000;

    remove(&mut state, "item-2", &ctx()).expect("remove queued");

    assert_eq!(state.playlist.len(), 1);
    assert_eq!(state.playlist[0].id, "item-1", "the head stays current");
    assert_eq!(state.playback.timeline_anchor_ms, 12_345);
    assert_eq!(state.playback.server_now_ms, NOW - 1_000);
}

/// Reordering behind the head keeps the current item and its timeline.
#[test]
fn reorder_below_the_head_keeps_timeline() {
    let mut state = create_room_state("room-1", "owner-1", OwnerKind::User, NOW);
    state.playlist.push(item("item-1", Some(10.0)));
    state.playlist.push(item("item-2", Some(20.0)));
    state.playback.timeline_anchor_ms = 7_000;

    reorder(&mut state, 1, 1, &ctx()).expect("reorder");

    assert_eq!(state.playlist[0].id, "item-1", "the head stays current");
    assert_eq!(state.playback.timeline_anchor_ms, 7_000);
}
