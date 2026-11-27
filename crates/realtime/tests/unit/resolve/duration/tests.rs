//! Pure coverage for the duration probe trigger and stamp.

use serde_json::json;

use bakawatch_realtime::dispatch::snapshot::build_snapshot_message;
use bakawatch_realtime::playlist::cmd::PlaylistCtx;
use bakawatch_realtime::resolve::duration::{
    duration_job_for, known_duration_secs, stamp_duration,
};
use bakawatch_schema::room::create_room_state;
use bakawatch_schema::room::{OwnerKind, PlaylistItem};
use bakawatch_schema::ws::ServerMessage;

fn stamp_ctx() -> PlaylistCtx<'static> {
    PlaylistCtx {
        actor_id: None,
        now_ms: 200,
        playlist_limit: 100,
        action_log_limit: 500,
    }
}

fn ready_item(id: &str, source: &str, playable: &str) -> PlaylistItem {
    PlaylistItem {
        sponsor_segments: Vec::new(),
        chapters: Vec::new(),
        id: id.to_owned(),
        name: "clip".to_owned(),
        source_kind: bakawatch_schema::room::ItemSourceKind::RemoteUrl,
        playback_mode: "direct".to_owned(),
        source_url: source.to_owned(),
        playable_url: playable.to_owned(),
        ingest_status: "ready".to_owned(),
        ..Default::default()
    }
}

fn state_with(item: PlaylistItem) -> bakawatch_schema::room::RoomState {
    let mut state = create_room_state("room-1", "owner-1", OwnerKind::User, 100);
    state.playlist.push(item);
    state
}

#[test]
fn item_without_duration_needs_a_probe() {
    let state = state_with(ready_item(
        "item-1",
        "https://cdn.example/v.mp4",
        "https://cdn.example/v.mp4",
    ));
    let job = duration_job_for(&state, "room-1", "item-1").expect("unknown duration needs a probe");
    assert_eq!(job.room_id, "room-1");
    assert_eq!(job.item_id, "item-1");
    assert_eq!(job.fetch_url, "https://cdn.example/v.mp4");
}

#[test]
fn item_with_a_known_duration_is_never_probed() {
    // What yt-dlp already gives (YouTube/Vimeo) lands here too: resolver and
    // client write-backs both stamp `durationSeconds`, and the probe rule is
    // "unknown only", so known items are never re-probed.
    for extra in [
        json!({"durationSeconds": 90.0}),
        json!({"durationMs": 90_000.0}),
    ] {
        let mut item = ready_item(
            "item-1",
            "https://www.youtube.com/watch?v=abc123",
            "https://www.youtube.com/watch?v=abc123",
        );
        if let Some(secs) = extra
            .get("durationSeconds")
            .and_then(serde_json::Value::as_f64)
        {
            item.duration_seconds = Some(secs);
        }
        if let Some(ms) = extra.get("durationMs").and_then(serde_json::Value::as_f64) {
            item.duration_ms = Some(ms);
        }
        assert!(
            duration_job_for(&state_with(item), "room-1", "item-1").is_none(),
            "known durations are never probed, including YouTube items: {extra}"
        );
    }
    // A zero/negative duration is not a duration: still unknown.
    let mut item = ready_item(
        "item-1",
        "https://cdn.example/v.mp4",
        "https://cdn.example/v.mp4",
    );
    item.duration_seconds = Some(0.0);
    assert!(
        duration_job_for(&state_with(item), "room-1", "item-1").is_some(),
        "non-positive durations stay unknown"
    );
}

#[test]
fn relay_playable_is_never_probed() {
    // Relay items carry a same-origin proxy path: ffprobe must never read it.
    let state = state_with(ready_item(
        "item-1",
        "https://www.youtube.com/watch?v=abc123",
        "/api/media/proxy/token123",
    ));
    assert!(
        duration_job_for(&state, "room-1", "item-1").is_none(),
        "proxy-path playables are not probeable"
    );
}

#[test]
fn resolving_live_or_missing_items_need_no_probe() {
    let mut resolving = ready_item(
        "item-1",
        "https://cdn.example/v.mp4",
        "https://cdn.example/v.mp4",
    );
    resolving.ingest_status = "resolving".to_owned();
    assert!(duration_job_for(&state_with(resolving), "room-1", "item-1").is_none());

    let mut live = ready_item(
        "item-1",
        "https://cdn.example/live.m3u8",
        "https://cdn.example/live.m3u8",
    );
    live.is_live = Some(true);
    assert!(duration_job_for(&state_with(live), "room-1", "item-1").is_none());

    let state = state_with(ready_item(
        "item-1",
        "https://cdn.example/v.mp4",
        "https://cdn.example/v.mp4",
    ));
    assert!(duration_job_for(&state, "room-1", "missing").is_none());
}

#[test]
fn probe_result_is_stored_as_duration_seconds() {
    let mut state = state_with(ready_item(
        "item-1",
        "https://cdn.example/v.mp4",
        "https://cdn.example/v.mp4",
    ));
    assert!(
        stamp_duration(
            &mut state,
            "item-1",
            "https://cdn.example/v.mp4",
            10.0,
            &stamp_ctx()
        )
        .is_ok()
    );
    assert_eq!(
        state.playlist[0].duration_seconds,
        Some(10.0),
        "the probe result is stored as durationSeconds"
    );
    assert_eq!(known_duration_secs(&state.playlist[0]), Some(10.0));
    // The stamp fans out with the next snapshot like other playlist writes.
    let snap = build_snapshot_message(&state, false);
    let ServerMessage::RoomSnapshot(snapshot) = snap else {
        panic!("expected room:snapshot");
    };
    assert_eq!(
        snapshot.payload.state.playlist[0].duration_seconds,
        Some(10.0)
    );
    // Once known, the item is never probed or stamped again: one probe max.
    assert!(duration_job_for(&state, "room-1", "item-1").is_none());
    let before = state.clone();
    assert!(
        stamp_duration(
            &mut state,
            "item-1",
            "https://cdn.example/v.mp4",
            12.0,
            &stamp_ctx()
        )
        .is_err()
    );
    assert_eq!(state, before, "a refused stamp changes nothing");
    assert_eq!(
        state.playlist[0].duration_seconds,
        Some(10.0),
        "a second stamp never overwrites: one probe max"
    );
}

#[test]
fn failed_probe_leaves_the_item_unchanged() {
    let mut state = state_with(ready_item(
        "item-1",
        "https://cdn.example/v.mp4",
        "https://cdn.example/v.mp4",
    ));
    let before = state.clone();
    // A failed probe never reaches the stamp (the job returns `None` first);
    // even a direct bad-value stamp is refused without touching the item.
    for bad in [f64::NAN, -3.0, f64::INFINITY] {
        assert!(
            stamp_duration(
                &mut state,
                "item-1",
                "https://cdn.example/v.mp4",
                bad,
                &stamp_ctx()
            )
            .is_err()
        );
    }
    assert!(
        stamp_duration(
            &mut state,
            "missing",
            "https://cdn.example/v.mp4",
            10.0,
            &stamp_ctx()
        )
        .is_err()
    );
    let item = state
        .playlist
        .iter()
        .find(|i| i.id == "item-1")
        .expect("item");
    assert_eq!(item.duration_seconds, None);
    assert_eq!(known_duration_secs(item), None);
    assert_eq!(state, before, "a refused stamp changes nothing");
    // Still unknown, so the next resolve may try again exactly once more —
    // the job decision itself is unchanged by the failure.
    assert!(duration_job_for(&state, "room-1", "item-1").is_some());
}
