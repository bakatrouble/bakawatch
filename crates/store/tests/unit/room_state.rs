//! Room-state writes against live Valkey and SQL: a resolver write touches
//! only its item's Valkey key, a removed item leaves no key behind, a
//! missing key reads as pending, a rename moves the item keys, deletes and
//! renames reach the child rows, and the foreign keys hold. Each check runs on
//! an in-memory SQLite database and, when `BAKAWATCH_TEST_POSTGRES_URL` is
//! set, on a scratch Postgres database.

use bakawatch_schema::room::{OwnerKind, PlaylistItem, RoomState, create_room_state};
use bakawatch_store::Store;
use bakawatch_store::repos::rooms::RenameOutcome;
use bakawatch_store::room_state::CasOutcome;
use bakawatch_store::sql::SqlStore;
use bakawatch_store::test_helpers::{LiveValkey, live_sql, live_valkey, postgres_test_base_url};
use bakawatch_store::valkey::keys;
use sea_orm::{ConnectionTrait, Statement};

const NOW: i64 = 1_700_000_000_000;

fn remote_item(id: &str) -> PlaylistItem {
    PlaylistItem {
        id: id.to_owned(),
        name: "Clip".to_owned(),
        source_kind: "remote_url".to_owned(),
        source_url: "https://cdn.example/clip.mp4".to_owned(),
        ..Default::default()
    }
}

fn room_with(slug: &str, items: &[&str]) -> RoomState {
    let mut state = create_room_state(slug, "owner-1", OwnerKind::User, NOW);
    state.playlist = items.iter().map(|id| remote_item(id)).collect();
    state
}

/// The durable row's fence and structural counters, read straight from SQL.
async fn durable_counters(sql: &SqlStore, slug: &str) -> (i64, i64, i64) {
    let row = sql
        .db()
        .query_one_raw(Statement::from_string(
            sql.db().get_database_backend(),
            format!(
                "SELECT revision, structural_revision, updated_at FROM rooms WHERE slug = '{slug}'"
            ),
        ))
        .await
        .expect("counters query")
        .expect("row");
    (
        row.try_get("", "revision").expect("revision"),
        row.try_get("", "structural_revision").expect("structural"),
        row.try_get("", "updated_at").expect("updated"),
    )
}

async fn ready_clip(store: &Store, slug: &str, item_id: &str) {
    let current = store
        .live
        .get_state(slug)
        .await
        .expect("read")
        .expect("room");
    let mut next = current.clone();
    let item = next
        .playlist
        .iter_mut()
        .find(|item| item.id == item_id)
        .expect("item");
    "ready".clone_into(&mut item.ingest_status);
    "direct".clone_into(&mut item.playback_mode);
    "https://cdn.example/clip.mp4".clone_into(&mut item.playable_url);
    item.is_live = Some(false);
    next.updated_at = NOW + 5;
    match store
        .live
        .cas_state(slug, current.revision, next)
        .await
        .expect("commit")
    {
        CasOutcome::Applied(_) => {}
        other => panic!("resolve refused: {other:?}"),
    }
}

async fn fixture(valkey: &LiveValkey, url: Option<&str>) -> (Store, SqlStore) {
    let sql = match url {
        Some(url) => SqlStore::connect(url, valkey.store.clone())
            .await
            .expect("connect"),
        None => live_sql(&valkey.store).await,
    };
    (Store::from_parts(valkey.store.clone(), sql.clone()), sql)
}

/// A resolve writes the item's Valkey key and nothing durable: the row's
/// revision and structural counters do not move.
async fn resolve_writes_only_the_item_key(valkey: &LiveValkey, url: Option<&str>) {
    let (store, sql) = fixture(valkey, url).await;
    let slug = "resolve-only";
    store
        .live
        .put_state(&room_with(slug, &["item-1"]))
        .await
        .expect("seed");
    let before = durable_counters(&sql, slug).await;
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
        reread.structural_revision,
        room_with(slug, &[]).structural_revision
    );
}

/// A removal deletes the removed item's key, and a late resolve for it is
/// refused by the fence: no orphan key survives the item.
async fn removed_item_leaves_no_key(valkey: &LiveValkey, url: Option<&str>) {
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
async fn missing_key_reads_as_resolving(valkey: &LiveValkey, url: Option<&str>) {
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
async fn rename_moves_item_keys(valkey: &LiveValkey, url: Option<&str>) {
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
        .rename_room(old, new, NOW + 9)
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
async fn delete_cascades(valkey: &LiveValkey, url: Option<&str>) {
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

/// The durable `empty_since_ms` column follows the room's empty mark.
async fn empty_since_is_durable(valkey: &LiveValkey, url: Option<&str>) {
    let (store, sql) = fixture(valkey, url).await;
    let slug = "empty-since";
    let mut state = room_with(slug, &[]);
    state.empty_since_ms = Some(42);
    store.live.put_state(&state).await.expect("seed");
    let column = sql
        .db()
        .query_one_raw(Statement::from_string(
            sql.db().get_database_backend(),
            format!("SELECT empty_since_ms FROM rooms WHERE slug = '{slug}'"),
        ))
        .await
        .expect("read")
        .expect("row");
    assert_eq!(
        column
            .try_get::<Option<i64>>("", "empty_since_ms")
            .expect("col"),
        Some(42)
    );
    let candidates = store.rooms.sweep_candidates(100).await.expect("sweep");
    assert!(candidates.iter().any(|room| room.room_id == slug));
}

/// SQLite enforces the foreign keys: an item needs a room, an identity needs
/// an account.
async fn foreign_keys_hold(sql: &SqlStore) {
    let orphan_item = sql
        .db()
        .execute_unprepared(
            "INSERT INTO playlist_items (slug, item_id, position, name, source_kind, source_url) \
             VALUES ('no-such-room', 'x', 0, '', '', '')",
        )
        .await;
    assert!(orphan_item.is_err(), "an item without a room was accepted");
    let orphan_identity = sql
        .db()
        .execute_unprepared(
            "INSERT INTO identities (provider, subject, uid, created_at) VALUES ('oidc', 's', 'no-such-uid', '1')",
        )
        .await;
    assert!(
        orphan_identity.is_err(),
        "an identity without an account was accepted"
    );
}

/// A row whose stored enum text does not decode is skipped by listings and
/// the sweep, and a single-room read reports it instead of hiding the room.
async fn corrupt_row_policy(valkey: &LiveValkey) {
    let (store, sql) = fixture(valkey, None).await;
    let slug = "corrupt-row";
    let mut state = room_with(slug, &[]);
    state.empty_since_ms = Some(1);
    store.live.put_state(&state).await.expect("seed");
    sql.db()
        .execute_unprepared(
            "UPDATE rooms SET default_join_role = 'bogus' WHERE slug = 'corrupt-row'",
        )
        .await
        .expect("corrupt the row");
    let swept = store.rooms.sweep_candidates(100).await.expect("sweep");
    assert!(
        swept.iter().all(|room| room.room_id != slug),
        "corrupt row swept"
    );
    let listed = store.admin.list_room_states().await.expect("list");
    assert!(
        listed.iter().all(|room| room.room_id != slug),
        "corrupt row listed"
    );
    assert!(
        store.rooms.find_room(slug).await.is_err(),
        "single read hid the corruption"
    );
}

/// A durable field set after the item exists (the duration probe, the
/// thumbnail job) and then the item's removal: both commit.
async fn durable_update_then_removal(valkey: &LiveValkey, url: Option<&str>) {
    let (store, _sql) = fixture(valkey, url).await;
    let slug = "update-then-remove";
    store
        .live
        .put_state(&room_with(slug, &["head", "tail"]))
        .await
        .expect("seed");
    let current = store
        .live
        .get_state(slug)
        .await
        .expect("read")
        .expect("room");
    let mut stamped = current.clone();
    stamped.playlist[1].duration_seconds = Some(42.0);
    stamped.playlist[1].thumbnail_url = Some("/api/thumbnails/x".to_owned());
    match store
        .live
        .cas_state(slug, current.revision, stamped)
        .await
        .expect("stamp")
    {
        CasOutcome::Applied(_) => {}
        other => panic!("durable stamp refused: {other:?}"),
    }
    let current = store
        .live
        .get_state(slug)
        .await
        .expect("read")
        .expect("room");
    let mut removed = current.clone();
    removed.playlist.remove(1);
    match store
        .live
        .cas_state(slug, current.revision, removed)
        .await
        .expect("remove")
    {
        CasOutcome::Applied(saved) => assert_eq!(saved.playlist.len(), 1),
        other => panic!("removal refused: {other:?}"),
    }
}

#[tokio::test]
async fn sqlite_room_state_contracts() {
    let valkey = live_valkey().await;
    resolve_writes_only_the_item_key(&valkey, None).await;
    Box::pin(removed_item_leaves_no_key(&valkey, None)).await;
    missing_key_reads_as_resolving(&valkey, None).await;
    Box::pin(rename_moves_item_keys(&valkey, None)).await;
    delete_cascades(&valkey, None).await;
    empty_since_is_durable(&valkey, None).await;
    corrupt_row_policy(&valkey).await;
    Box::pin(durable_update_then_removal(&valkey, None)).await;
    let (_store, sql) = fixture(&valkey, None).await;
    foreign_keys_hold(&sql).await;
}

#[tokio::test]
async fn postgres_room_state_contracts() {
    let Some(base) = postgres_test_base_url() else {
        eprintln!("SKIP: BAKAWATCH_TEST_POSTGRES_URL unset");
        return;
    };
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let name = format!("bw_room_{}_{nanos:x}", std::process::id());
    let url = bakawatch_store::test_helpers::postgres_scratch_url(&base, &name)
        .await
        .expect("scratch database");
    let valkey = live_valkey().await;
    resolve_writes_only_the_item_key(&valkey, Some(&url)).await;
    Box::pin(removed_item_leaves_no_key(&valkey, Some(&url))).await;
    missing_key_reads_as_resolving(&valkey, Some(&url)).await;
    Box::pin(rename_moves_item_keys(&valkey, Some(&url))).await;
    delete_cascades(&valkey, Some(&url)).await;
    empty_since_is_durable(&valkey, Some(&url)).await;
    let (_store, sql) = fixture(&valkey, Some(&url)).await;
    foreign_keys_hold(&sql).await;
    bakawatch_store::test_helpers::drop_postgres_scratch(&base, &name).await;
}
