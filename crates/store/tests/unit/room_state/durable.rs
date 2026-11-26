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
            .try_get::<Option<time::OffsetDateTime>>("", "empty_since_ms")
            .expect("col"),
        Some(time::OffsetDateTime::from_unix_timestamp_nanos(42_000_000).expect("in range"))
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

/// Millisecond values round-trip through the date-time columns: the record
/// reads back with the same millis, and the entity reads the same instant.
pub(super) async fn millis_round_trip(valkey: &LiveValkey, url: Option<&str>) {
    use bakawatch_store::sql::entities::room;
    use sea_orm::EntityTrait;
    let (store, sql) = fixture(valkey, url).await;
    let slug = "millis-round-trip";
    let mut state = room_with(slug, &[]);
    state.created_at = 1_700_000_000_123;
    state.empty_since_ms = Some(1_700_000_000_007);
    store.live.put_state(&state).await.expect("seed");
    let back = store
        .rooms
        .find_room(slug)
        .await
        .expect("read")
        .expect("room");
    assert_eq!(back.created_at, 1_700_000_000_123, "created_at in millis");
    assert_eq!(
        back.empty_since_ms,
        Some(1_700_000_000_007),
        "empty mark in millis"
    );
    let row = room::Entity::find_by_id(slug.to_owned())
        .one(sql.db())
        .await
        .expect("entity read")
        .expect("row");
    assert_eq!(
        row.created_at.unix_timestamp_nanos(),
        1_700_000_000_123_000_000,
        "the column holds the same instant"
    );
    assert_eq!(
        row.empty_since_ms
            .map(time::OffsetDateTime::unix_timestamp_nanos),
        Some(1_700_000_000_007_000_000)
    );
}

/// The sweep's cutoff is inclusive and exact to the millisecond, including
/// values whose fraction makes the stored text order differ from the instant
/// order (a whole second against a fractional one).
pub(super) async fn sweep_is_exact_at_subsecond_boundaries(valkey: &LiveValkey, url: Option<&str>) {
    let (store, _sql) = fixture(valkey, url).await;
    for (slug, since) in [
        ("sweep-whole", 10_000),
        ("sweep-edge", 10_200),
        ("sweep-later", 10_500),
    ] {
        let mut state = room_with(slug, &[]);
        state.empty_since_ms = Some(since);
        store.live.put_state(&state).await.expect("seed");
    }
    let mut due: Vec<String> = store
        .rooms
        .sweep_candidates(10_200)
        .await
        .expect("sweep")
        .into_iter()
        .map(|room| room.room_id)
        .filter(|id| id.starts_with("sweep-"))
        .collect();
    due.sort();
    assert_eq!(due, ["sweep-edge", "sweep-whole"]);
}
