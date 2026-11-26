use std::net::IpAddr;
use std::time::Duration;

use tokio::sync::broadcast;

use bakawatch_media::local::serve::{RangeRefusal, RangeService, serve};
use bakawatch_media::local::{PendingChunks, ProviderTable, issue_viewer_capability};
use bakawatch_store::Store;
use bakawatch_store::media::LocalMediaMeta;

const VIEWER: &str = "viewer";
const OWNER: &str = "owner";
const CONTENT: &[u8] = b"01234567";

fn service(store: Store, providers: ProviderTable) -> RangeService {
    let (events, _) = broadcast::channel(8);
    RangeService {
        store,
        events,
        pending: PendingChunks::default(),
        providers,
        provider_timeout: Duration::from_millis(50),
        client_ip: bakawatch_ratelimit::keys::ClientIpExtractor::new(),
    }
}

/// A ready 8-byte media whose only block is already cached, so a read never
/// needs the provider round trip.
async fn seed(store: &Store, id: &str, room: &str) {
    let meta = LocalMediaMeta {
        id: id.to_owned(),
        room_id: room.to_owned(),
        owner_user_id: OWNER.to_owned(),
        name: "clip.webm".to_owned(),
        size_bytes: Some(CONTENT.len() as u64),
        content_type: Some("video/webm".to_owned()),
        ready: true,
        abr: None,
    };
    store.media.meta_put(&meta).await.unwrap();
    store.media.block_put(id, 0, CONTENT).await.unwrap();
}

fn client_ip() -> IpAddr {
    "10.0.0.7".parse().unwrap()
}

fn unique(prefix: &str) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    format!("{prefix}-{}-{nanos}", std::process::id())
}

#[tokio::test]
async fn owner_offline_answers_410_and_keeps_the_viewer_capability() {
    let store = bakawatch_store::test_helpers::live_store().await;
    let room = unique("serve-offline-room");
    let id = unique("serve-offline-media");
    seed(&store, &id, &room).await;
    let vt = issue_viewer_capability(&store, &room, VIEWER)
        .await
        .unwrap();
    let providers = ProviderTable::default();
    let svc = service(store.clone(), providers.clone());

    // Owner away: the valid viewer gets the owner-offline refusal, not 403.
    let offline = serve(
        &svc,
        &id,
        Some(&vt),
        Some(VIEWER),
        Some(client_ip()),
        Some("bytes=0-3"),
    )
    .await;
    assert_eq!(offline.unwrap_err(), RangeRefusal::OwnerOffline);

    // A wrong token is still a 403 while the owner is away.
    let forged = serve(
        &svc,
        &id,
        Some("forged"),
        Some(VIEWER),
        Some(client_ip()),
        Some("bytes=0-3"),
    )
    .await;
    assert_eq!(forged.unwrap_err(), RangeRefusal::InvalidCapability);

    // Owner back: the same capability serves bytes again, no remint needed.
    providers.mark_ready(&room, &id, OWNER, 1);
    let served = serve(
        &svc,
        &id,
        Some(&vt),
        Some(VIEWER),
        Some(client_ip()),
        Some("bytes=0-3"),
    )
    .await
    .unwrap();
    assert_eq!(served.bytes, b"0123");
}
