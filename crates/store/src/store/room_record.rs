//! Room record persistence: the durable half in SQL, the ephemeral half in
//! Valkey, and the CAS rules for each.
//!
//! The two halves are written independently: a write that changes only
//! ephemeral fields (presence, playback, action log) never touches SQL, and
//! a write that changes only durable fields (playlist, settings, roles)
//! never rewrites the live record.

use sea_orm::QueryOrder;
use sea_orm::entity::prelude::*;
use sea_orm::sea_query::Expr;
use sea_orm::{ColumnTrait, Condition, QueryFilter, Set};

use bakawatch_schema::room::RoomState;
use bakawatch_schema::room::split::{DurableRoom, EphemeralRoom};

use crate::sql::entities::room;
use crate::sql::{SqlStoreError, is_unique_violation};
use crate::valkey::{StoreError, keys};

/// One durable row: the record plus its fencing revision.
#[derive(Clone, Debug)]
pub(crate) struct DurableRow {
    /// The durable half.
    pub record: DurableRoom,
    /// Column revision (the durable CAS fence).
    pub revision: i64,
}

/// Read the durable half, or `None` when the room has no row.
pub(crate) async fn durable_load(
    db: &DatabaseConnection,
    slug: &str,
) -> Result<Option<DurableRow>, SqlStoreError> {
    let Some(row) = room::Entity::find_by_id(slug.to_owned()).one(db).await? else {
        return Ok(None);
    };
    let record: DurableRoom = serde_json::from_str(&row.state_json)?;
    Ok(Some(DurableRow {
        record,
        revision: row.revision,
    }))
}

/// Insert the room's durable row. `Ok(false)` when the slug already exists.
pub(crate) async fn durable_insert(
    db: &DatabaseConnection,
    record: &DurableRoom,
    empty_since_ms: Option<i64>,
) -> Result<bool, SqlStoreError> {
    let state_json = serde_json::to_string(record)?;
    let row = room::ActiveModel {
        slug: Set(record.room_id.clone()),
        owner_id: Set(record.owner_id.clone()),
        owner_kind: Set(owner_kind_str(record.owner_kind).to_owned()),
        permanent: Set(record.permanent),
        display_name: Set(record.display_name.clone()),
        empty_since_ms: Set(empty_since_ms),
        state_json: Set(state_json),
        revision: Set(0),
        created_at: Set(record.owner_updated_at),
        updated_at: Set(record.updated_at),
    };
    match room::Entity::insert(row).exec(db).await {
        Ok(_) => Ok(true),
        Err(err) if is_unique_violation(&err) => Ok(false),
        Err(err) => Err(err.into()),
    }
}

/// Replace the durable half when the row is still at `expected_revision`.
/// Returns `true` when the row moved; `false` means a concurrent writer won.
pub(crate) async fn durable_cas(
    db: &DatabaseConnection,
    record: &DurableRoom,
    expected_revision: i64,
) -> Result<bool, SqlStoreError> {
    let state_json = serde_json::to_string(record)?;
    let result = room::Entity::update_many()
        .col_expr(room::Column::StateJson, Expr::value(state_json))
        .col_expr(room::Column::OwnerId, Expr::value(record.owner_id.clone()))
        .col_expr(
            room::Column::OwnerKind,
            Expr::value(owner_kind_str(record.owner_kind)),
        )
        .col_expr(room::Column::Permanent, Expr::value(record.permanent))
        .col_expr(
            room::Column::DisplayName,
            Expr::value(record.display_name.clone()),
        )
        .col_expr(room::Column::UpdatedAt, Expr::value(record.updated_at))
        .col_expr(room::Column::Revision, Expr::value(expected_revision + 1))
        .filter(room::Column::Slug.eq(record.room_id.clone()))
        .filter(room::Column::Revision.eq(expected_revision))
        .exec(db)
        .await?;
    Ok(result.rows_affected == 1)
}

/// Rooms owned by `uid`, in no particular order.
pub(crate) async fn durable_list_owned(
    db: &DatabaseConnection,
    uid: &str,
) -> Result<Vec<DurableRoom>, SqlStoreError> {
    Ok(room::Entity::find()
        .filter(
            Condition::all()
                .add(room::Column::OwnerId.eq(uid.to_owned()))
                .add(
                    room::Column::OwnerKind
                        .eq(owner_kind_str(bakawatch_schema::room::OwnerKind::User)),
                ),
        )
        .all(db)
        .await?
        .into_iter()
        .filter_map(|row| serde_json::from_str::<DurableRoom>(&row.state_json).ok())
        .collect())
}

/// Every durable room, in slug order.
pub(crate) async fn durable_list_all(
    db: &DatabaseConnection,
) -> Result<Vec<DurableRoom>, SqlStoreError> {
    Ok(room::Entity::find()
        .order_by_asc(room::Column::Slug)
        .all(db)
        .await?
        .into_iter()
        .filter_map(|row| serde_json::from_str::<DurableRoom>(&row.state_json).ok())
        .collect())
}

/// Remove the durable row. Absent rows are ignored.
pub(crate) async fn durable_remove(
    db: &DatabaseConnection,
    slug: &str,
) -> Result<(), SqlStoreError> {
    room::Entity::delete_by_id(slug.to_owned()).exec(db).await?;
    Ok(())
}

/// Read the ephemeral half. A missing, unreadable, or pre-split record reads
/// as the empty live record (`None` means the room has no live half at all).
pub(crate) async fn ephemeral_load(
    cache: &crate::valkey::Store,
    room_id: &str,
) -> Result<Option<EphemeralRoom>, StoreError> {
    let raw: Option<String> = cache.get(&keys::room_state(room_id)).await?;
    Ok(raw.and_then(|json| serde_json::from_str(&json).ok()))
}

/// Write the ephemeral half, without a fence (fresh claim path).
pub(crate) async fn ephemeral_put(
    cache: &crate::valkey::Store,
    room_id: &str,
    next: &EphemeralRoom,
) -> Result<(), StoreError> {
    let json = serde_json::to_string(next)
        .map_err(|err| StoreError::client_detail("room live", err.to_string()))?;
    cache.set(&keys::room_state(room_id), &json).await
}

/// Replace the ephemeral half when the stored revision is still `expected`.
pub(crate) async fn ephemeral_cas(
    cache: &crate::valkey::Store,
    room_id: &str,
    expected: u64,
    next: &EphemeralRoom,
) -> Result<bool, StoreError> {
    let json = serde_json::to_string(next)
        .map_err(|err| StoreError::client_detail("room live", err.to_string()))?;
    let expected = expected.to_string();
    let (applied, _current): (i32, String) = cache
        .eval(
            crate::room_state::ROOM_STATE_CAS_SCRIPT,
            &[keys::room_state(room_id).as_str()],
            &[expected.as_str(), json.as_str()],
        )
        .await?;
    Ok(applied == 1)
}

/// Merge the row with its live half; a room without a live record still
/// reads (fresh live defaults).
pub(crate) fn merged(durable: DurableRoom, ephemeral: Option<EphemeralRoom>) -> RoomState {
    let now = durable.updated_at;
    bakawatch_schema::room::split::merge(
        durable,
        ephemeral.unwrap_or_else(|| EphemeralRoom::empty(now)),
    )
}

fn owner_kind_str(kind: bakawatch_schema::room::OwnerKind) -> &'static str {
    match kind {
        bakawatch_schema::room::OwnerKind::User => "user",
        bakawatch_schema::room::OwnerKind::Anonymous => "anonymous",
    }
}
