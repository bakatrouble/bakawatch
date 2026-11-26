use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use bakawatch_egress::dns::SystemDns;
use bakawatch_egress::guard::AllowList;
use bakawatch_media::model::{ResolveFailure, ResolvedMedia};
use bakawatch_realtime::config::WsConfig;
use bakawatch_realtime::resolve::first_play::{FirstPlayTarget, ResolveOnce, resolve_item_once};
use bakawatch_schema::room::{OwnerKind, PlaylistItem, create_room_state};
use bakawatch_store::valkey::keys;

const ROOM: &str = "r-first-play";
const ITEM: &str = "i1";

/// One `resolving` item, saved on a live store with a fresh keyspace.
async fn seeded_store() -> bakawatch_store::Store {
    let store = bakawatch_store::test_helpers::live_store().await;
    let mut state = create_room_state(ROOM, "u1", OwnerKind::User, 1_700_000_000_000);
    state.playlist.push(PlaylistItem {
        sponsor_segments: Vec::new(),
        chapters: Vec::new(),
        id: ITEM.to_owned(),
        name: "seed".to_owned(),
        source_kind: "remote_url".to_owned(),
        playback_mode: String::new(),
        source_url: "https://cdn.example/x.mp4".to_owned(),
        playable_url: String::new(),
        ingest_status: "resolving".to_owned(),
        extra: HashMap::new(),
    });
    store.live.put_state(&state).await.expect("seed");
    store
}

/// A resolve that outlives the lease TTL keeps its lease, so a second
/// advance (or the reclaim pass) does not run the resolver again.
#[tokio::test]
async fn resolve_longer_than_ttl_keeps_lease_and_is_not_rerun() {
    let store = seeded_store().await;
    let mut serve = WsConfig::test_config();
    // `lock_heartbeat_ttl_secs(0)` floors at 10 s: the first resolve runs
    // 11.5 s, longer than the TTL.
    serve.ytdlp_timeout_ms = 0;
    let allow = AllowList::from_entries(&[]).expect("allow list");
    let target = FirstPlayTarget {
        serve: &serve,
        allow: &allow,
        actor_id: None,
        room_id: ROOM,
        item_id: ITEM,
    };
    let lease_key = keys::ytdlp_resolve_lease(ROOM, ITEM);
    let second_runs = Arc::new(AtomicUsize::new(0));

    let first = resolve_item_once(&store, &SystemDns, &target, |_url, _name| async {
        tokio::time::sleep(Duration::from_millis(11_500)).await;
        Err::<ResolvedMedia, ResolveFailure>(ResolveFailure::MetadataFailed("slow".to_owned()))
    });
    let probe = async {
        // Past the 10 s TTL, while the first resolve still runs.
        tokio::time::sleep(Duration::from_millis(10_500)).await;
        let owner = store
            .leases
            .lease_owner(&lease_key)
            .await
            .expect("read lease");
        assert!(
            owner.is_some(),
            "lease expired while the resolve was running"
        );
        let runs = second_runs.clone();
        let second = resolve_item_once(&store, &SystemDns, &target, move |_url, _name| {
            runs.fetch_add(1, Ordering::SeqCst);
            async {
                Err::<ResolvedMedia, ResolveFailure>(ResolveFailure::MetadataFailed(
                    "second".to_owned(),
                ))
            }
        })
        .await;
        assert!(
            matches!(second, ResolveOnce::Skipped),
            "a second advance must not resolve while the first holds the lease"
        );
    };

    let (outcome, ()) = tokio::join!(first, probe);
    assert!(
        matches!(outcome, ResolveOnce::Applied(_)),
        "first resolve saved"
    );
    assert_eq!(second_runs.load(Ordering::SeqCst), 0, "resolver re-run");
    let owner = store
        .leases
        .lease_owner(&lease_key)
        .await
        .expect("read lease");
    assert!(owner.is_none(), "lease released after the resolve");
}
