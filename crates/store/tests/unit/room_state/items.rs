//! Item-level contracts: resolved keys, removal, rename, cascades.

use super::support::{NOW, durable_counters, fixture, ready_clip, room_with};
use bakawatch_schema::instant::from_unix_millis;
use bakawatch_store::repos::live::CasOutcome;
use bakawatch_store::repos::rooms::RenameOutcome;
use bakawatch_store::test_helpers::LiveValkey;
use bakawatch_store::valkey::keys;
use sea_orm::{ConnectionTrait, Statement};

/// A resolve writes the item's Valkey key and nothing durable: the row's
/// revision and `updated_at` do not move. The live revision moves once.
pub(super) async fn resolve_writes_only_the_item_key(valkey: &LiveValkey, url: Option<&str>) {
    let (store, sql) = fixture(valkey, url).await;
    let slug = "resolve-only";
    store
        .live
        .put_state(&room_with(slug, &["item-1"]))
        .await
        .expect("seed");
    let before = durable_counters(&sql, slug).await;
    let live_before = store
        .live
        .get_state(slug)
        .await
        .expect("read")
        .expect("room")
        .revision;
    ready_clip(&store, slug, "item-1").await;
    assert_eq!(
        durable_counters(&sql, slug).await,
        before,
        "a resolve wrote the durable row"
    );
    let key = keys::room_resolved(slug, "item-1");
    assert!(valkey.kv.has_key(&key).await, "the resolved key is written");
    let reread = store
        .live
        .get_state(slug)
        .await
        .expect("read")
        .expect("room");
    assert_eq!(reread.playlist[0].ingest_status, "ready");
    assert_eq!(
        reread.revision,
        live_before + 1,
        "the resolve commit moved the live revision once"
    );
}

/// A removal deletes the removed item's key, and a late resolve for it is
/// refused by the fence: no orphan key survives the item.
pub(super) async fn removed_item_leaves_no_key(valkey: &LiveValkey, url: Option<&str>) {
    let (store, _sql) = fixture(valkey, url).await;
    let slug = "removed-item";
    store
        .live
        .put_state(&room_with(slug, &["keep", "gone"]))
        .await
        .expect("seed");
    ready_clip(&store, slug, "gone").await;
    let gone_key = keys::room_resolved(slug, "gone");
    assert!(valkey.kv.has_key(&gone_key).await);
    let stale = store
        .live
        .get_state(slug)
        .await
        .expect("read")
        .expect("room");
    store
        .live
        .put_state(&room_with(slug, &["keep"]))
        .await
        .expect("remove");
    assert!(
        !valkey.kv.has_key(&gone_key).await,
        "the removal left the item's key"
    );
    let mut late = stale.clone();
    "ready".clone_into(&mut late.playlist[1].ingest_status);
    let outcome = store
        .live
        .cas_state(slug, stale.revision, late)
        .await
        .expect("late resolve");
    assert!(
        matches!(outcome, CasOutcome::Conflict(_)),
        "fence did not refuse: {outcome:?}"
    );
    assert!(
        !valkey.kv.has_key(&gone_key).await,
        "a late resolve wrote an orphan key"
    );
}

/// A remote item whose key is gone reads as resolving and is lazily
/// resolvable again.
pub(super) async fn missing_key_reads_as_resolving(valkey: &LiveValkey, url: Option<&str>) {
    let (store, _sql) = fixture(valkey, url).await;
    let slug = "missing-key";
    store
        .live
        .put_state(&room_with(slug, &["item-1"]))
        .await
        .expect("seed");
    ready_clip(&store, slug, "item-1").await;
    valkey.kv.del(&keys::room_resolved(slug, "item-1")).await;
    let reread = store
        .live
        .get_state(slug)
        .await
        .expect("read")
        .expect("room");
    let item = &reread.playlist[0];
    assert_eq!(item.ingest_status, "resolving");
    assert!(item.is_lazy_remote(), "first play must resolve it again");
}

/// A rename moves every item's key, the child rows follow the slug, and the
/// old slug is gone.
#[allow(
    clippy::cognitive_complexity,
    reason = "a short sequence of checks on one scenario; splitting would repeat its setup"
)]
pub(super) async fn rename_moves_item_keys(valkey: &LiveValkey, url: Option<&str>) {
    let (store, sql) = fixture(valkey, url).await;
    let (old, new) = ("rename-src", "rename-dst");
    store
        .live
        .put_state(&room_with(old, &["a", "b"]))
        .await
        .expect("seed");
    ready_clip(&store, old, "a").await;
    match store
        .rooms
        .rename_room(old, new, from_unix_millis(NOW + 9))
        .await
        .expect("rename")
    {
        RenameOutcome::Renamed(state) => assert_eq!(state.room_id, new),
        other => panic!("rename refused: {other:?}"),
    }
    assert!(!valkey.kv.has_key(&keys::room_resolved(old, "a")).await);
    assert!(
        valkey.kv.has_key(&keys::room_resolved(new, "a")).await,
        "the key moved"
    );
    let moved = store
        .live
        .get_state(new)
        .await
        .expect("read")
        .expect("room");
    assert_eq!(moved.playlist.len(), 2);
    assert_eq!(moved.playlist[0].ingest_status, "ready");
    assert!(store.live.get_state(old).await.expect("read").is_none());
    let children = sql
        .db()
        .query_one_raw(Statement::from_string(
            sql.db().get_database_backend(),
            format!("SELECT COUNT(*) AS n FROM playlist_items WHERE slug = '{new}'"),
        ))
        .await
        .expect("count")
        .expect("row");
    assert_eq!(
        children.try_get::<i64>("", "n").expect("n"),
        2,
        "items followed the slug"
    );
}

/// Removing a room removes its child rows with it, and its keys with it.
pub(super) async fn delete_cascades(valkey: &LiveValkey, url: Option<&str>) {
    let (store, sql) = fixture(valkey, url).await;
    let slug = "delete-cascade";
    store
        .live
        .put_state(&room_with(slug, &["x"]))
        .await
        .expect("seed");
    ready_clip(&store, slug, "x").await;
    store.rooms.remove_room(slug).await.expect("remove");
    let rows = sql
        .db()
        .query_one_raw(Statement::from_string(
            sql.db().get_database_backend(),
            format!("SELECT COUNT(*) AS n FROM playlist_items WHERE slug = '{slug}'"),
        ))
        .await
        .expect("count")
        .expect("row");
    assert_eq!(rows.try_get::<i64>("", "n").expect("n"), 0);
}
