//! Fixtures and read helpers for the room-state contracts.

use bakawatch_schema::room::{OwnerKind, PlaylistItem, RoomState, create_room_state};
use bakawatch_store::Store;
use bakawatch_store::room_state::CasOutcome;
use bakawatch_store::sql::SqlStore;
use bakawatch_store::test_helpers::{LiveValkey, live_sql};
use sea_orm::{ConnectionTrait, Statement};

pub(super) const NOW: i64 = 1_700_000_000_000;

pub(super) fn remote_item(id: &str) -> PlaylistItem {
    PlaylistItem {
        id: id.to_owned(),
        name: "Clip".to_owned(),
        source_kind: bakawatch_schema::room::ItemSourceKind::RemoteUrl,
        source_url: "https://cdn.example/clip.mp4".to_owned(),
        ..Default::default()
    }
}

pub(super) fn room_with(slug: &str, items: &[&str]) -> RoomState {
    let mut state = create_room_state(slug, "owner-1", OwnerKind::User, NOW);
    state.playlist = items.iter().map(|id| remote_item(id)).collect();
    state
}

/// The `updated_at` of the durable row in unix millis (the entity's instant).
async fn updated_millis(sql: &SqlStore, slug: &str) -> i64 {
    use sea_orm::EntityTrait;
    let row = bakawatch_store::sql::entities::room::Entity::find_by_id(slug.to_owned())
        .one(sql.db())
        .await
        .expect("updated read")
        .expect("row");
    i64::try_from(row.updated_at.unix_timestamp_nanos() / 1_000_000).expect("millis")
}

/// The durable row's fence and structural counters, read straight from SQL.
pub(super) async fn durable_counters(sql: &SqlStore, slug: &str) -> (i64, i64, i64) {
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
        updated_millis(sql, slug).await,
    )
}

pub(super) async fn ready_clip(store: &Store, slug: &str, item_id: &str) {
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

pub(super) async fn fixture(valkey: &LiveValkey, url: Option<&str>) -> (Store, SqlStore) {
    let sql = match url {
        Some(url) => SqlStore::connect(url, valkey.store.clone())
            .await
            .expect("connect"),
        None => live_sql(&valkey.store).await,
    };
    (Store::from_parts(valkey.store.clone(), sql.clone()), sql)
}
