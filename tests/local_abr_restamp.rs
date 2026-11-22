//! ABR restamp: publishing an ABR set restamps the parent
//! playlist item's `playable_url` to the HLS master path
//! (`/api/media/local/{id}/hls`), replacing the single-file range path that
//! `local-media:ready` stamped. Fake backend, no network.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::dbg_macro,
    clippy::todo,
    clippy::unimplemented
)]
// Test-only crate: tests fail loudly on bugs instead of threading typed
// errors everywhere (see `Cargo.toml [lints]`).

use std::collections::HashMap;

use serde_json::{Value, json};

use bakasync_domain::state::{OwnerKind, PlaylistItem, Role, create_room_state};
use bakasync_realtime::hub::backend::RoomBackend;
use bakasync_ws::{ClientMessage, SocketState, WsState};

const ROOM: &str = "room-1";
const PARENT: &str = "parent-1";
const OWNER: &str = "owner-1";

fn envelope(value: Value) -> ClientMessage {
    serde_json::from_value(value).unwrap()
}

#[tokio::test]
async fn abr_publish_restamps_parent_playable_to_hls() {
    let state = WsState::new();
    if let RoomBackend::Fake(fake) = state.backend() {
        let mut room = create_room_state(ROOM, OWNER, OwnerKind::User, 1_700_000_000_000);
        room.playlist.push(PlaylistItem {
            id: "item-0".to_owned(),
            name: "clip.mp4".to_owned(),
            source_kind: "local_file".to_owned(),
            playback_mode: "relay".to_owned(),
            source_url: String::new(),
            playable_url: format!("/api/media/local/{PARENT}"),
            ingest_status: "ready".to_owned(),
            extra: HashMap::from([("localMediaId".to_owned(), json!(PARENT))]),
        });
        fake.lock().await.rooms.insert(ROOM.to_owned(), room);
    } else {
        panic!("expected the fake backend");
    }
    state.providers().mark_ready(ROOM, PARENT, OWNER, 7);
    let (tx, mut rx) = tokio::sync::mpsc::channel(8);
    let mut sock = SocketState::new(7);
    sock.rooms.insert(ROOM.to_owned());
    sock.user_id = Some(OWNER.to_owned());
    sock.role = Role::Owner;
    let ok = Box::pin(bakasync_ws::dispatch_inbound_envelope(
        &state,
        &tx,
        &mut sock,
        &None,
        envelope(json!({
            "type": "local-media:abr:publish",
            "roomId": ROOM,
            "parentLocalMediaId": PARENT,
            "durationSec": 120.0,
            "variants": [{
                "localMediaId": "a",
                "height": 720,
                "bandwidth": 1_000_000,
                "label": "720p",
                "mimeType": "video/mp4",
                "sizeBytes": 5_000_000,
                "name": "a.mp4",
            }],
        })),
    ))
    .await;
    assert!(ok);
    let _ = rx.recv().await;
    if let RoomBackend::Fake(fake) = state.backend() {
        let guard = fake.lock().await;
        let room = guard.rooms.get(ROOM).expect("room kept");
        let item = room
            .playlist
            .iter()
            .find(|item| item.extra.get("localMediaId").and_then(Value::as_str) == Some(PARENT))
            .expect("parent item kept");
        assert_eq!(
            item.playable_url,
            format!("/api/media/local/{PARENT}/hls"),
            "parent item points at the HLS master"
        );
        assert!(item.playable_url.ends_with("/hls"));
    } else {
        panic!("expected the fake backend");
    }
}
