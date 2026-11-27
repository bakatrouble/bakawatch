use std::collections::HashSet;
use std::net::IpAddr;
use std::time::Duration;

use tokio::sync::broadcast;

use bakawatch_media::local::serve::{RangeRefusal, RangeService, serve};
use bakawatch_media::local::{PendingChunks, ProviderTable, issue_viewer_capability};
use bakawatch_store::repos::media::LocalMediaMeta;

const VIEWER: &str = "guest";
const OWNER: &str = "owner";

fn client_ip() -> IpAddr {
    "10.0.0.9".parse().unwrap()
}

fn unique(prefix: &str) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    format!("{prefix}-{}-{nanos}", std::process::id())
}

/// A provider read publishes `local-media:read` addressed to the owner: the
/// event carries the owner as target, and only the owner's sockets pass the
/// fan-out filter. Guests in the room never receive it.
#[tokio::test]
async fn provider_read_is_addressed_to_the_owner_only() {
    let store = bakawatch_store::test_helpers::live_store().await;
    let room = unique("target-room");
    let id = unique("target-media");
    // Ready and online, but no cached block: the read must go to the provider.
    let meta = LocalMediaMeta {
        id: id.clone(),
        room_id: room.clone(),
        owner_user_id: OWNER.to_owned(),
        name: "clip.webm".to_owned(),
        size_bytes: Some(8),
        content_type: Some("video/webm".to_owned()),
        ready: true,
    };
    store.media.meta_put(&meta).await.unwrap();
    let vt = issue_viewer_capability(&store, &room, VIEWER)
        .await
        .unwrap();
    let providers = ProviderTable::default();
    providers.mark_ready(&room, &id, OWNER, 1);
    let (events, mut rx) = broadcast::channel(8);
    let svc = RangeService {
        store: store.clone(),
        events,
        pending: PendingChunks::default(),
        providers,
        provider_timeout: Duration::from_millis(50),
        client_ip: bakawatch_ratelimit::keys::ClientIpExtractor::new(),
    };

    // Nobody answers, so the read times out; the published event is the point.
    let outcome = serve(
        &svc,
        &id,
        Some(&vt),
        Some(VIEWER),
        Some(client_ip()),
        Some("bytes=0-3"),
    )
    .await;
    assert_eq!(outcome.unwrap_err(), RangeRefusal::ProviderTimeout);

    let event = rx.try_recv().expect("the read was published");
    assert_eq!(event.room_id.as_deref(), Some(room.as_str()));
    assert_eq!(event.target_user_id.as_deref(), Some(OWNER));
    assert_eq!(event.value.message_type(), "local-media:read");
    let bakawatch_schema::ws::ServerMessage::LocalMediaRead(read) = &event.value else {
        panic!("expected local-media:read");
    };
    assert_eq!(read.target_user_id, OWNER);

    let members = HashSet::from([room.clone()]);
    assert!(event.delivers_to(&members, Some(OWNER)));
    assert!(!event.delivers_to(&members, Some(VIEWER)));
    assert!(!event.delivers_to(&members, None));
}
