//! Playback command tests (T11): pure state mutations, no Valkey.
//!
//! Each command updates the room state as specified; invalid rates are
//! rejected; seeks clamp to the item duration; every success bumps the
//! generation, stamps the clock, and appends an action-log entry. The guest
//! gate itself is covered in `dispatch::router`'s unit tests (T10 runs before
//! any of this code).

use serde_json::json;

use bakasync::realtime::{
    LoopMode, OwnerKind, PlaybackError, PlaybackOp, PlaylistItem, RoomState, apply_op,
    create_room_state, playback_control_event as control_event,
};

fn rig() -> RoomState {
    create_room_state("room-1", "owner-1", OwnerKind::User, 1000)
}

#[test]
fn pause_freezes_projected_playhead_and_logs() {
    let mut s = rig();
    s.playback.paused = false;
    s.playback.timeline_anchor_ms = 1000;
    s.playback.server_now_ms = 4000;
    s.playback.playback_rate = 2.0;
    apply_op(
        &mut s,
        PlaybackOp::Pause,
        &json!({"currentTimeMs": 1234}),
        "owner-1",
        5000,
        500,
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
    apply_op(
        &mut s,
        PlaybackOp::Play,
        &json!({"currentTimeMs": 99_999}),
        "owner-1",
        2000,
        500,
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
    s.playlist.push(PlaylistItem {
        id: "item-1".to_owned(),
        extra: [("durationSeconds".to_owned(), json!(60.0))]
            .into_iter()
            .collect(),
        ..Default::default()
    });
    apply_op(
        &mut s,
        PlaybackOp::Seek,
        &json!({"targetMs": 120_000}),
        "owner-1",
        3000,
        500,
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
    apply_op(
        &mut s,
        PlaybackOp::Seek,
        &json!({"targetMs": 50_000}),
        "owner-1",
        3000,
        500,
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
            apply_op(&mut rig(), PlaybackOp::Seek, &bad, "u", 1, 500),
            Err(PlaybackError::InvalidPayload)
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
        let result = apply_op(&mut s, PlaybackOp::Rate, &payload, "u", 1000, 500);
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
fn loop_modes_set_and_log_transitions_only() {
    let mut s = rig();
    apply_op(
        &mut s,
        PlaybackOp::LoopVideo,
        &json!({"mode": "once"}),
        "u",
        1000,
        500,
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
    apply_op(
        &mut s,
        PlaybackOp::LoopVideo,
        &json!({"mode": "once"}),
        "u",
        1001,
        500,
    )
    .expect("loop");
    assert_eq!(s.generation, generation + 1);
    assert_eq!(s.action_log.len(), logs);
    apply_op(
        &mut s,
        PlaybackOp::LoopPlaylist,
        &json!({"mode": "always"}),
        "u",
        1002,
        500,
    )
    .expect("loop");
    assert_eq!(s.playback.playlist_loop, LoopMode::Always);
    assert_eq!(
        s.action_log
            .last()
            .expect("log")
            .detail
            .as_ref()
            .expect("detail")["scope"],
        "playlist"
    );
    assert_eq!(
        apply_op(
            &mut rig(),
            PlaybackOp::LoopVideo,
            &json!({"mode": "sometimes"}),
            "u",
            1,
            500
        ),
        Err(PlaybackError::InvalidPayload)
    );
}

#[test]
fn server_clock_never_moves_backwards() {
    let mut s = rig();
    apply_op(&mut s, PlaybackOp::Play, &json!({}), "u", 5000, 500).expect("play");
    apply_op(&mut s, PlaybackOp::Play, &json!({}), "u", 5000, 500).expect("play");
    assert_eq!(s.playback.server_now_ms, 5001);
}

#[test]
fn control_event_carries_section_2_3_shape() {
    let mut s = rig();
    apply_op(&mut s, PlaybackOp::Play, &json!({}), "u", 7000, 500).expect("play");
    let event = control_event(&s, 7001);
    assert_eq!(
        (event["type"].as_str(), event["roomId"].as_str()),
        (Some("room:control"), Some("room-1"))
    );
    assert_eq!(event["payload"]["generation"], 2);
    assert_eq!(event["payload"]["currentIndex"], 0);
    assert_eq!(event["payload"]["updatedAt"], 7000);
    assert_eq!(event["payload"]["serverWallNowMs"], 7001);
    assert_eq!(event["payload"]["playback"]["paused"], false);
}
