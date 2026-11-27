use base64::Engine as _;

use bakawatch_media::local::relay::encode_chunk_frame;
use bakawatch_realtime::hub::RoomHub;
use bakawatch_realtime::hub::local_media::{self, ReadyMeta};
use bakawatch_schema::room::{OwnerKind, create_room_state};
use bakawatch_schema::ws::ServerMessage;
use bakawatch_store::repos::media::LocalMediaMeta;

const OWNER_SOCKET: u64 = 1;
const GUEST_SOCKET: u64 = 2;

fn unique(prefix: &str) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    format!("{prefix}-{}-{nanos}", std::process::id())
}

/// Only the socket that serves the parked read's media may answer it. A
/// guest's chunk, JSON or binary, leaves the read parked; the owner's
/// socket completes it.
#[tokio::test]
async fn only_the_serving_socket_completes_a_parked_read() {
    let hub = RoomHub::new(bakawatch_store::test_helpers::live_store().await);
    let room = unique("chunk-room");
    let media = unique("chunk-media");
    hub.providers()
        .mark_ready(&room, &media, "owner", OWNER_SOCKET);
    let (id, mut parked) = hub.pending_chunks().begin(&room, &media);
    let data = [4u8, 5, 6];
    let encoded = base64::engine::general_purpose::STANDARD.encode(data);

    // Guest answers as JSON, then as a binary frame: both are dropped.
    let reply =
        local_media::accept_chunk_json(&hub, GUEST_SOCKET, &id, Some(&media), Some(&encoded), None);
    assert!(reply.is_empty());
    local_media::accept_chunk_frame(&hub, GUEST_SOCKET, &encode_chunk_frame(&id, &data));
    assert!(
        parked.try_recv().is_err(),
        "a guest answer must not complete the read"
    );
    assert_eq!(hub.pending_chunks().pending_count(), 1);

    // The owner's socket completes it.
    local_media::accept_chunk_frame(&hub, OWNER_SOCKET, &encode_chunk_frame(&id, &data));
    assert_eq!(parked.try_recv(), Ok(Ok(data.to_vec())));
    assert_eq!(hub.pending_chunks().pending_count(), 0);
}

/// A socket cannot announce a media that another user owns: the record and
/// the provider presence stay as they were.
#[tokio::test]
async fn a_guest_cannot_announce_another_users_media() {
    let store = bakawatch_store::test_helpers::live_store().await;
    let hub = RoomHub::new(store.clone());
    let room = unique("ready-room");
    let media = unique("ready-media");
    let state = create_room_state(&room, "owner", OwnerKind::User, 1_700_000_000_000);
    store.live.put_state(&state).await.expect("seed room");
    let owned = LocalMediaMeta {
        id: media.clone(),
        room_id: room.clone(),
        owner_user_id: "owner".to_owned(),
        name: "clip.webm".to_owned(),
        size_bytes: Some(8),
        content_type: Some("video/webm".to_owned()),
        ready: false,
    };
    store.media.meta_put(&owned).await.expect("seed meta");

    let meta = ReadyMeta {
        name: "stolen".to_owned(),
        size_bytes: Some(8),
        content_type: Some("video/webm".to_owned()),
    };
    let reply = local_media::mark_ready(&hub, &room, "guest", GUEST_SOCKET, &media, meta).await;
    assert_eq!(reply.len(), 1);
    assert_eq!(reply[0].message_type(), "room:error");
    let ServerMessage::RoomError(error) = &reply[0] else {
        panic!("expected room:error");
    };
    assert_eq!(error.payload.code, "unauthorized");
    assert!(!hub.providers().is_online(&room, &media));
    let stored = store
        .media
        .meta_get(&media)
        .await
        .expect("read meta")
        .expect("meta");
    assert_eq!(stored.owner_user_id, "owner");
    assert_eq!(stored.name, "clip.webm");
}
