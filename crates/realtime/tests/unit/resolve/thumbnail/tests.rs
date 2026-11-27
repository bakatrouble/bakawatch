//! Pure coverage for the thumbnail trigger and stamp.

use bakawatch_realtime::dispatch::snapshot::build_snapshot_message;
use bakawatch_realtime::resolve::thumbnail::{
    apply_thumbnail_result, item_thumbnail_url, thumbnail_job_for,
};
use bakawatch_schema::room::create_room_state;
use bakawatch_schema::room::{OwnerKind, PlaylistItem};
use bakawatch_schema::ws::ServerMessage;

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
fn direct_item_needs_a_job() {
    let state = state_with(ready_item(
        "item-1",
        "https://cdn.example/v.mp4",
        "https://cdn.example/v.mp4",
    ));
    let job = thumbnail_job_for(&state, "room-1", "item-1").expect("direct item needs a job");
    assert_eq!(job.room_id, "room-1");
    assert_eq!(job.item_id, "item-1");
    assert_eq!(job.fetch_url, "https://cdn.example/v.mp4");
    assert_eq!(job.key.len(), 64);
    assert!(
        !job.key.contains("cdn.example"),
        "the key must not expose the url"
    );
}

#[test]
fn relay_playable_never_reaches_ffmpeg() {
    // Relay items carry a same-origin proxy path: ffmpeg must never read it.
    let state = state_with(ready_item(
        "item-1",
        "https://www.youtube.com/watch?v=abc123",
        "/api/media/proxy/token123",
    ));
    assert!(
        thumbnail_job_for(&state, "room-1", "item-1").is_none(),
        "proxy-path playables are not fetchable"
    );
}

#[test]
fn resolving_or_stamped_items_need_no_job() {
    let mut resolving = ready_item(
        "item-1",
        "https://cdn.example/v.mp4",
        "https://cdn.example/v.mp4",
    );
    resolving.ingest_status = "resolving".to_owned();
    assert!(thumbnail_job_for(&state_with(resolving), "room-1", "item-1").is_none());

    let mut state = state_with(ready_item(
        "item-1",
        "https://cdn.example/v.mp4",
        "https://cdn.example/v.mp4",
    ));
    assert!(apply_thumbnail_result(
        &mut state,
        "item-1",
        &"k".repeat(64),
        true,
        200
    ));
    assert!(thumbnail_job_for(&state, "room-1", "item-1").is_none());
    assert!(thumbnail_job_for(&state, "room-1", "missing").is_none());
}

#[test]
fn generation_failure_leaves_the_item_without_thumbnail() {
    let mut state = state_with(ready_item(
        "item-1",
        "https://cdn.example/v.mp4",
        "https://cdn.example/v.mp4",
    ));
    assert!(!apply_thumbnail_result(
        &mut state,
        "item-1",
        &"k".repeat(64),
        false,
        200
    ));
    let item = state
        .playlist
        .iter()
        .find(|i| i.id == "item-1")
        .expect("item");
    assert_eq!(item_thumbnail_url(item), None);
    assert_eq!(item.thumbnail_url, None);
}

#[test]
fn snapshot_carries_thumbnail_after_a_generation_result() {
    let mut state = state_with(ready_item(
        "item-1",
        "https://cdn.example/v.mp4",
        "https://cdn.example/v.mp4",
    ));
    let key = bakawatch_media::thumbnail::keys::thumbnail_key("https://cdn.example/v.mp4");
    assert!(apply_thumbnail_result(
        &mut state, "item-1", &key, true, 200
    ));
    let snap = build_snapshot_message(&state, false);
    let ServerMessage::RoomSnapshot(snapshot) = snap else {
        panic!("expected room:snapshot");
    };
    let row = &snapshot.payload.state.playlist[0];
    assert_eq!(
        row.thumbnail_url.as_deref(),
        Some(format!("/api/thumbnails/{key}").as_str()),
        "snapshot carries the served thumbnail url"
    );
    // A repeat stamp is a no-op: the first url wins, no revision churn.
    let before = state.clone();
    assert!(!apply_thumbnail_result(
        &mut state, "item-1", &key, true, 300
    ));
    assert_eq!(state, before);
}
