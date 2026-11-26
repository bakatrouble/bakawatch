//! Durable-row contracts: `empty_since`, foreign keys, corrupt rows, update then removal.

use super::support::{fixture, room_with};
use bakawatch_store::room_state::CasOutcome;
use bakawatch_store::sql::SqlStore;
use bakawatch_store::test_helpers::LiveValkey;
use sea_orm::{ConnectionTrait, Statement};

/// The durable `empty_since_ms` column follows the room's empty mark.
pub(super) async fn empty_since_is_durable(valkey: &LiveValkey, url: Option<&str>) {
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
pub(super) async fn foreign_keys_hold(sql: &SqlStore) {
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

/// A row with a value that does not decode (a negative counter) is skipped by
/// listings and the sweep, and a single-room read reports it instead of
/// hiding the room. Fixed-set text columns are enum-typed in the entity, so
/// an out-of-set value fails the row query itself (see the schema docs).
pub(super) async fn corrupt_row_policy(valkey: &LiveValkey) {
    let (store, sql) = fixture(valkey, None).await;
    let slug = "corrupt-row";
    let mut state = room_with(slug, &[]);
    state.empty_since_ms = Some(1);
    store.live.put_state(&state).await.expect("seed");
    sql.db()
        .execute_unprepared("UPDATE rooms SET admission_version = -1 WHERE slug = 'corrupt-row'")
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
pub(super) async fn durable_update_then_removal(valkey: &LiveValkey, url: Option<&str>) {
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
