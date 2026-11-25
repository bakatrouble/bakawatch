//! Playback command tests (T11): pure state mutations, no Valkey.
//!
//! Each command updates the room state as specified; invalid rates are
//! rejected; seeks clamp to the item duration; every success bumps the
//! generation, stamps the clock, and appends an action-log entry. The guest
//! gate itself is covered in `dispatch::router`'s unit tests (T10 runs before
//! any of this code).
//!
//! Commands run through the typed path: [`decode_command`] validates the
//! flat envelope through the `ws::schema` struct, [`apply_command`] mutates.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::dbg_macro,
    clippy::todo,
    clippy::unimplemented,
    reason = "test code: panics and dbg output are the failure report"
)]
// Test-only crate: tests fail loudly on bugs instead of threading typed
// errors everywhere (see `Cargo.toml [lints]`).

use serde_json::{Value, json};

use bakawatch_realtime::room::playback::{apply_command, control_event};
use bakawatch_schema::room::create_room_state;
use bakawatch_schema::room::{LoopMode, OwnerKind, RoomState};
use bakawatch_schema::shared::playback::command::decode_command;
use bakawatch_schema::shared::{PlaybackCommand, PlaybackError};

fn rig() -> RoomState {
    create_room_state("room-1", "owner-1", OwnerKind::User, 1000)
}

/// Decode a fields-only payload as the flat envelope for `msg_type`, then
/// apply it. `Err` is the `invalid_payload` the transport would nack.
fn run(
    state: &mut RoomState,
    msg_type: &str,
    fields: Value,
    actor: &str,
    now: i64,
) -> Result<(), PlaybackError> {
    let mut envelope = fields;
    envelope
        .as_object_mut()
        .expect("fields object")
        .insert("type".to_owned(), Value::String(msg_type.to_owned()));
    let cmd: PlaybackCommand = decode_command(msg_type, &envelope)?;
    apply_command(state, &cmd, actor, now, 500);
    Ok(())
}

#[test]
fn pause_freezes_projected_playhead_and_logs() {
    let mut s = rig();
    s.playback.paused = false;
    s.playback.timeline_anchor_ms = 1000;
    s.playback.server_now_ms = 4000;
    s.playback.playback_rate = 2.0;
    run(
        &mut s,
        "playback:pause",
        json!({"currentTimeMs": 1234}),
        "owner-1",
        5000,
    )
    .expect("pause");
    assert!(s.playback.paused);
    assert_eq!(s.playback.timeline_anchor_ms, 3000);
    assert_eq!(s.playback.server_now_ms, 5000);
    assert_eq!(s.generation, 2);
    assert_eq!(s.structural_revision, 2);
    assert_eq!(s.updated_at, 5000);
    let entry = s.action_log.last().expect("log entry");
    assert_eq!(
        (entry.action.as_str(), entry.actor_id.as_deref()),
        ("playback:pause", Some("owner-1"))
    );
    assert_eq!(entry.detail.as_ref().expect("detail")["atMs"], 3000);
    assert_eq!(
        entry.detail.as_ref().expect("detail")["clientCurrentTimeMs"].as_f64(),
        Some(1234.0)
    );
}

#[test]
fn play_unpauses_without_trusting_client_time() {
    let mut s = rig();
    run(
        &mut s,
        "playback:play",
        json!({"currentTimeMs": 99_999}),
        "owner-1",
        2000,
    )
    .expect("play");
    assert!(!s.playback.paused);
    // Anchor comes from the projection (0 while paused), not the client value.
    assert_eq!(s.playback.timeline_anchor_ms, 0);
    assert_eq!(s.action_log.last().expect("log").action, "playback:unpause");
}

#[test]
fn seek_clamps_to_item_duration_and_advances_clock() {
    let mut s = rig();
    s.playlist.push(bakawatch_schema::room::PlaylistItem {
        id: "item-1".to_owned(),
        extra: [("durationSeconds".to_owned(), json!(60.0))]
            .into_iter()
            .collect(),
        ..Default::default()
    });
    run(
        &mut s,
        "playback:seek",
        json!({"targetMs": 120_000}),
        "owner-1",
        3000,
    )
    .expect("seek");
    assert_eq!(s.playback.timeline_anchor_ms, 60_000);
    assert_eq!(s.playback.server_now_ms, 3000);
    let entry = s.action_log.last().expect("log");
    assert_eq!(entry.action, "playback:seek");
    let detail = entry.detail.as_ref().expect("detail");
    assert_eq!(detail["fromMs"], json!(0));
    assert_eq!(detail["toMs"], json!(60_000));
}

#[test]
fn seek_without_duration_rejects_bad_targets_only() {
    let mut s = rig();
    run(
        &mut s,
        "playback:seek",
        json!({"targetMs": 50_000}),
        "owner-1",
        3000,
    )
    .expect("seek");
    assert_eq!(s.playback.timeline_anchor_ms, 50_000);
    for bad in [
        json!({}),
        json!({"targetMs": -1}),
        json!({"targetMs": 86_400_001}),
        json!({"targetMs": "x"}),
    ] {
        assert_eq!(
            run(&mut rig(), "playback:seek", bad, "u", 1),
            Err(PlaybackError::InvalidPayload)
        );
    }
}

#[test]
fn seek_typed_decoding_rejects_bad_envelopes() {
    // Valid envelope decodes through the struct; each invalid shape nacks
    // `invalid_payload`, covering every decode failure of the seek family.
    decode_command(
        "playback:seek",
        &json!({"type": "playback:seek", "targetMs": 1000.0}),
    )
    .expect("valid seek decodes");
    for bad in [
        json!({"type": "playback:seek"}),
        json!({"type": "playback:seek", "targetMs": -1.0}),
        json!({"type": "playback:seek", "targetMs": 86_400_000.0 + 1.0}),
        json!({"type": "playback:seek", "targetMs": "fast"}),
        json!({"type": "playback:seek", "targetMs": f64::NAN}),
    ] {
        assert_eq!(
            decode_command("playback:seek", &bad).unwrap_err(),
            PlaybackError::InvalidPayload,
            "reject {bad}"
        );
    }
    // Unknown message types never decode as playback commands.
    assert_eq!(
        decode_command("playlist:add:url", &json!({"type": "playlist:add:url"})).unwrap_err(),
        PlaybackError::InvalidPayload
    );
}

#[test]
fn play_pause_typed_decoding_rejects_bad_envelopes() {
    // Valid envelopes (with and without the advisory playhead) decode.
    decode_command("playback:play", &json!({"type": "playback:play"})).expect("bare play decodes");
    decode_command(
        "playback:pause",
        &json!({"type": "playback:pause", "currentTimeMs": 12.5}),
    )
    .expect("pause with advisory time decodes");
    // Out-of-range or wrongly typed advisory times are `invalid_payload`.
    for bad in [
        json!({"type": "playback:play", "currentTimeMs": -1.0}),
        json!({"type": "playback:play", "currentTimeMs": 86_400_000.0 + 1.0}),
        json!({"type": "playback:pause", "currentTimeMs": "soon"}),
    ] {
        assert_eq!(
            decode_command("playback:play", &bad).map(|_| ()),
            decode_command("playback:pause", &bad).map(|_| ()),
            "play and pause agree on {bad}"
        );
        assert_eq!(
            decode_command("playback:play", &bad).unwrap_err(),
            PlaybackError::InvalidPayload,
            "reject {bad}"
        );
    }
}

#[test]
fn rate_bounds_reject_out_of_range() {
    for (payload, want) in [
        (json!({"playbackRate": 0.25}), true),
        (json!({"playbackRate": 3.0}), true),
        (json!({"playbackRate": 1.5}), true),
        (json!({"playbackRate": 0.24}), false),
        (json!({"playbackRate": 3.01}), false),
        (json!({"playbackRate": "fast"}), false),
        (json!({}), false),
    ] {
        let mut s = rig();
        s.playback.paused = false;
        s.playback.server_now_ms = 900;
        let before = s.generation;
        let result = run(&mut s, "playback:rate", payload.clone(), "u", 1000);
        assert_eq!(result.is_ok(), want, "{payload}");
        if want {
            assert_eq!(
                s.playback.playback_rate,
                payload["playbackRate"].as_f64().expect("rate")
            );
            assert_eq!(s.generation, before + 1);
            assert_eq!(s.action_log.last().expect("log").action, "playback:rate");
        } else {
            assert_eq!(result, Err(PlaybackError::InvalidPayload));
            assert_eq!(s.generation, before, "rejected rate must not mutate");
        }
    }
}

#[test]
fn rate_typed_decoding_rejects_bad_envelopes() {
    decode_command(
        "playback:rate",
        &json!({"type": "playback:rate", "playbackRate": 1.5}),
    )
    .expect("valid rate decodes");
    for bad in [
        json!({"type": "playback:rate"}),
        json!({"type": "playback:rate", "playbackRate": 0.24}),
        json!({"type": "playback:rate", "playbackRate": 3.01}),
        json!({"type": "playback:rate", "playbackRate": "fast"}),
    ] {
        assert_eq!(
            decode_command("playback:rate", &bad).unwrap_err(),
            PlaybackError::InvalidPayload,
            "reject {bad}"
        );
    }
}

#[test]
fn loop_modes_set_and_log_transitions_only() {
    let mut s = rig();
    run(
        &mut s,
        "playback:loop:video",
        json!({"mode": "once"}),
        "u",
        1000,
    )
    .expect("loop");
    assert_eq!(s.playback.video_loop, LoopMode::Once);
    let entry = s.action_log.last().expect("log");
    assert_eq!(
        (
            entry.action.as_str(),
            entry.detail.as_ref().expect("detail")["scope"].as_str()
        ),
        ("playback:loop", Some("video"))
    );
    assert_eq!(
        (
            entry.detail.as_ref().expect("detail")["previousMode"].as_str(),
            entry.detail.as_ref().expect("detail")["nextMode"].as_str()
        ),
        (Some("off"), Some("once"))
    );
    // Same mode again: still bumps, logs nothing new.
    let (generation, logs) = (s.generation, s.action_log.len());
    run(
        &mut s,
        "playback:loop:video",
        json!({"mode": "once"}),
        "u",
        1001,
    )
    .expect("loop");
    assert_eq!(s.generation, generation + 1);
    assert_eq!(s.action_log.len(), logs);
    // Playlist loop is gone: the message type is no longer routed.
    assert!(
        run(
            &mut s,
            "playback:loop:playlist",
            json!({"mode": "always"}),
            "u",
            1002,
        )
        .is_err(),
        "playlist loop is not a command"
    );
}

#[test]
fn loop_typed_decoding_rejects_bad_envelopes() {
    decode_command(
        "playback:loop:video",
        &json!({"type": "playback:loop:video", "mode": "once"}),
    )
    .expect("valid loop decodes");
    for bad in [
        json!({"type": "playback:loop:video"}),
        json!({"type": "playback:loop:video", "mode": "sometimes"}),
        json!({"type": "playback:loop:playlist", "mode": 1}),
    ] {
        let msg_type = bad["type"].as_str().expect("type");
        assert_eq!(
            decode_command(msg_type, &bad).unwrap_err(),
            PlaybackError::InvalidPayload,
            "reject {bad}"
        );
    }
}

#[test]
fn server_clock_never_moves_backwards() {
    let mut s = rig();
    run(&mut s, "playback:play", json!({}), "u", 5000).expect("play");
    assert_eq!(s.playback.server_now_ms, 5000);
    // A repeat of the state the room is already in changes nothing.
    run(&mut s, "playback:play", json!({}), "u", 5000).expect("play");
    assert_eq!(s.playback.server_now_ms, 5000);
    // A real transition at an earlier wall time still moves the clock forward.
    run(&mut s, "playback:pause", json!({}), "u", 4000).expect("pause");
    assert_eq!(s.playback.server_now_ms, 5001);
}

#[test]
fn control_event_carries_section_2_3_shape() {
    let mut s = rig();
    run(&mut s, "playback:play", json!({}), "u", 7000).expect("play");
    let event = control_event(&s, 7001);
    assert_eq!(
        (event["type"].as_str(), event["roomId"].as_str()),
        (Some("room:control"), Some("room-1"))
    );
    assert_eq!(event["payload"]["generation"], 2);
    assert!(
        event["payload"]["position"].get("currentIndex").is_none(),
        "the position carries no index: the head is current"
    );
    assert_eq!(event["payload"]["updatedAt"], 7000);
    assert_eq!(event["payload"]["serverWallNowMs"], 7001);
    assert_eq!(event["payload"]["position"]["playback"]["paused"], false);
}
