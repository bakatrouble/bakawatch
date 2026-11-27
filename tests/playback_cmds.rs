//! Playback command tests (T11): pure state mutations, no Valkey.
//!
//! Each command updates the room state as specified; invalid rates are
//! rejected; seeks clamp to the item duration; every success bumps the
//! generation, stamps the clock, and appends an action-log entry. The guest
//! gate itself is covered in `dispatch::router`'s unit tests (T10 runs before
//! any of this code).
//!
//! Commands run through the typed path: [`decode_playback`] validates the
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

use bakawatch_schema::instant::from_unix_millis;
use serde_json::{Value, json};

use bakawatch_realtime::room::playback::{apply_command, control_event};
use bakawatch_schema::room::action_detail::{
    ActionLogDetail, PlaybackPauseDetail, PlaybackSeekDetail, StoredActionLogDetail,
};
use bakawatch_schema::room::create_room_state;
use bakawatch_schema::room::{OwnerKind, RoomState};
use bakawatch_schema::shared::{PlaybackCommand, PlaybackError, RoomControlPayload};
use bakawatch_schema::ws::ClientMessage;
use bakawatch_schema::ws::ServerMessage;
use bakawatch_schema::ws::client::playback_command_from_message;

fn rig() -> RoomState {
    create_room_state("room-1", "owner-1", OwnerKind::User, 1000)
}

/// Decode a flat envelope through the typed client-message union, as the
/// transport does: `msg_type` tags the envelope, then serde picks the variant.
/// `Err` is the `invalid_payload` the transport would nack.
fn decode_playback(msg_type: &str, envelope: &Value) -> Result<PlaybackCommand, PlaybackError> {
    let mut tagged = envelope.clone();
    if let Some(object) = tagged.as_object_mut() {
        object.insert("type".to_owned(), Value::String(msg_type.to_owned()));
    }
    let msg: ClientMessage =
        serde_json::from_value(tagged).map_err(|_| PlaybackError::InvalidPayload)?;
    playback_command_from_message(&msg)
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
    let cmd: PlaybackCommand = decode_playback(msg_type, &envelope)?;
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
    assert_eq!(s.updated_at, from_unix_millis(5000));
    let entry = s.action_log.last().expect("log entry");
    assert_eq!(
        (entry.action.as_str(), entry.actor_id.as_deref()),
        ("playback:pause", Some("owner-1"))
    );
    assert_eq!(
        entry.detail,
        Some(StoredActionLogDetail::Known(
            ActionLogDetail::PlaybackPause(PlaybackPauseDetail {
                at_ms: 3000,
                client_current_time_ms: Some(1234.0),
            })
        ))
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
        duration_seconds: Some(60.0),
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
    assert_eq!(
        entry.detail,
        Some(StoredActionLogDetail::Known(ActionLogDetail::PlaybackSeek(
            PlaybackSeekDetail {
                from_ms: 0,
                to_ms: 60_000,
            }
        )))
    );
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
    decode_playback(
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
            decode_playback("playback:seek", &bad).unwrap_err(),
            PlaybackError::InvalidPayload,
            "reject {bad}"
        );
    }
    // Unknown message types never decode as playback commands.
    assert_eq!(
        decode_playback("playlist:add:url", &json!({"type": "playlist:add:url"})).unwrap_err(),
        PlaybackError::InvalidPayload
    );
}

#[test]
fn play_pause_typed_decoding_rejects_bad_envelopes() {
    // Valid envelopes (with and without the advisory playhead) decode.
    decode_playback("playback:play", &json!({"type": "playback:play"})).expect("bare play decodes");
    decode_playback(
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
            decode_playback("playback:play", &bad).map(|_| ()),
            decode_playback("playback:pause", &bad).map(|_| ()),
            "play and pause agree on {bad}"
        );
        assert_eq!(
            decode_playback("playback:play", &bad).unwrap_err(),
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
    decode_playback(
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
            decode_playback("playback:rate", &bad).unwrap_err(),
            PlaybackError::InvalidPayload,
            "reject {bad}"
        );
    }
}

#[test]
fn video_and_playlist_loop_messages_are_removed() {
    // The loop commands were removed: neither type routes to a playback
    // handler, and the typed decoder refuses them.
    let mut s = rig();
    for msg_type in ["playback:loop:video", "playback:loop:playlist"] {
        assert!(
            run(&mut s, msg_type, json!({"mode": "once"}), "u", 1000).is_err(),
            "{msg_type} is not a command"
        );
        assert_eq!(
            decode_playback(msg_type, &json!({"type": msg_type, "mode": "once"})).unwrap_err(),
            PlaybackError::InvalidPayload,
            "{msg_type} does not decode"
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
    assert_eq!(event.message_type(), "room:control");
    assert_eq!(event.room_id(), Some("room-1"));
    let ServerMessage::RoomControl(control) = event else {
        panic!("expected room:control");
    };
    let RoomControlPayload::Playback(payload) = control.payload else {
        panic!("expected the playback shape");
    };
    assert_eq!(payload.generation, 2);
    assert_eq!(payload.updated_at.unix_timestamp(), 7);
    assert_eq!(payload.server_wall_now_ms, 7001);
    assert!(!payload.position.playback.paused);
}
