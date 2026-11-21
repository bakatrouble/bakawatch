//! SYNC-151 tests: `playlist:advance` with reason `ended` is only accepted
//! when the room's own projection has ended the current item.
//!
//! A guest's early `ended` report must nack `unauthorized` without changing
//! state; a guest report at the known duration (within tolerance) applies;
//! an unknown server-side duration only yields to a member with the
//! mutation permission. `skip` still applies on permission alone, with no
//! position check. All tests run through [`apply_sync_op`](super::playlist_live::apply_sync_op),
//! the exact function both backends (Fake and Live) call, so Fake/Live
//! parity holds by construction.

use std::collections::HashMap;

use serde_json::json;

use super::gate::UNAUTHORIZED_CODE;
use super::playlist_cmd::{PlaylistCmdError, PlaylistCtx};
use super::playlist_live::SyncOutcome;
use super::state::{OwnerKind, PlaylistItem, create_room_state};
use crate::media::url_safety::AllowList;
use crate::media::url_safety::dns::{DnsLookup, DnsLookupError};

/// DNS that never resolves: the advance arm never reaches it.
struct NoDns;

impl DnsLookup for NoDns {
    fn lookup(&self, _hostname: &str) -> Result<Vec<std::net::IpAddr>, DnsLookupError> {
        Err(DnsLookupError::Failed("no network in tests".to_owned()))
    }
}

const NOW: i64 = 1_700_000_000_000;

/// `false` is a guest (no mutation permission), `true` a mutator.
fn ended(
    state: &mut super::state::RoomState,
    item_id: &str,
    can_mutate: bool,
) -> Result<SyncOutcome, PlaylistCmdError> {
    run_advance(state, item_id, "ended", can_mutate)
}

/// Decode the flat advance envelope through the `ws::schema` struct, then run
/// the pure op — the same path the transport handler takes.
fn run_advance(
    state: &mut super::state::RoomState,
    item_id: &str,
    reason: &str,
    can_mutate: bool,
) -> Result<SyncOutcome, PlaylistCmdError> {
    let envelope = serde_json::json!({
        "type": "playlist:advance",
        "itemId": item_id,
        "reason": reason,
    });
    let cmd = crate::ws::schema::decode_playlist_command("playlist:advance", &envelope)
        .map_err(|_| PlaylistCmdError::BadPayload)?;
    super::playlist_live::apply_sync_op(
        state,
        &cmd,
        &ctx(),
        &NoDns,
        &AllowList::empty(),
        can_mutate,
    )
}

fn ctx() -> PlaylistCtx<'static> {
    PlaylistCtx {
        actor_id: Some("reporter-1"),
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

/// Two-item room paused at `anchor_ms` on the head item (the projection is
/// the anchor while paused, so the position is exact).
fn paused_state(head_duration: Option<f64>, anchor_ms: i64) -> super::state::RoomState {
    let mut state = create_room_state("room-1", "owner-1", OwnerKind::User, NOW);
    state.playlist.push(item("item-1", head_duration));
    state.playlist.push(item("item-2", Some(20.0)));
    state.playback.paused = true;
    state.playback.timeline_anchor_ms = anchor_ms;
    state.playback.server_now_ms = NOW;
    state
}

/// A guest `ended` at position 0 with a known 60 s duration is rejected
/// with `unauthorized` and the state is untouched.
#[test]
fn guest_ended_at_position_zero_with_known_duration_is_rejected() {
    let mut state = paused_state(Some(60.0), 0);
    let before = state.clone();

    let err = ended(&mut state, "item-1", false).expect_err("early guest ended must fail");

    assert_eq!(err, PlaylistCmdError::Unauthorized);
    assert_eq!(err.code(), UNAUTHORIZED_CODE);
    assert_eq!(state, before, "rejected ended changes nothing");
}

/// A guest `ended` 1 s before the known 60 s end (inside the 1.5 s
/// tolerance) applies: the head item leaves and the next item plays.
#[test]
fn guest_ended_within_tolerance_is_accepted() {
    let mut state = paused_state(Some(60.0), 59_000);

    let outcome = ended(&mut state, "item-1", false).expect("ended at the duration applies");

    assert!(matches!(outcome, SyncOutcome::Done));
    assert_eq!(state.playlist.len(), 1);
    assert_eq!(state.playlist[0].id, "item-2");
    assert!(!state.playback.paused);
    assert_eq!(state.playback.timeline_anchor_ms, 0);
}

/// A guest `ended` for an item whose duration the server does not know is
/// rejected with `unauthorized` and the state is untouched.
#[test]
fn guest_ended_with_unknown_duration_is_rejected() {
    let mut state = paused_state(None, 600_000);
    let before = state.clone();

    let err = ended(&mut state, "item-1", false).expect_err("guest ended must fail");

    assert_eq!(err, PlaylistCmdError::Unauthorized);
    assert_eq!(err.code(), UNAUTHORIZED_CODE);
    assert_eq!(state, before, "rejected ended changes nothing");
}

/// A member with the mutation permission may still end an item whose
/// duration the server does not know (a moderator's player really ended).
#[test]
fn mutator_ended_with_unknown_duration_is_accepted() {
    let mut state = paused_state(None, 600_000);

    let outcome = ended(&mut state, "item-1", true).expect("mutator ended applies");

    assert!(matches!(outcome, SyncOutcome::Done));
    assert_eq!(state.playlist.len(), 1);
    assert_eq!(state.playlist[0].id, "item-2");
    assert_eq!(state.playback.timeline_anchor_ms, 0);
}

/// `skip` stays permission-gated only: an owner skip at position 0 on a
/// known-duration item applies with no position check.
#[test]
fn owner_skip_applies_without_position_check() {
    let mut state = paused_state(Some(60.0), 0);

    let outcome = run_advance(&mut state, "item-1", "skip", true).expect("owner skip applies");

    assert!(matches!(outcome, SyncOutcome::Done));
    assert_eq!(state.playlist.len(), 1);
    assert_eq!(state.playlist[0].id, "item-2");
}

/// A guest `skip` is still rejected with `unauthorized`, even at the end.
#[test]
fn guest_skip_is_rejected() {
    let mut state = paused_state(Some(60.0), 60_000);
    let before = state.clone();

    let err = run_advance(&mut state, "item-1", "skip", false).expect_err("guest skip must fail");

    assert_eq!(err, PlaylistCmdError::Unauthorized);
    assert_eq!(err.code(), UNAUTHORIZED_CODE);
    assert_eq!(state, before, "rejected skip changes nothing");
}

/// A duplicate `ended` for the already-removed item is a no-op, never an
/// error: the state after the repeat equals the state after the advance.
#[test]
fn duplicate_ended_after_advance_is_noop() {
    let mut state = paused_state(Some(60.0), 60_000);
    ended(&mut state, "item-1", false).expect("first ended applies");
    let after_first = state.clone();

    let outcome = ended(&mut state, "item-1", false).expect("duplicate never errors");

    assert!(matches!(outcome, SyncOutcome::Done));
    assert_eq!(state, after_first);
}
