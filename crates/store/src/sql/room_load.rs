//! Batched loading of durable room records.
//!
//! One query per table: the room rows of a filter, then the child rows of
//! every room in those rows, fetched by slug in chunks. A page of rooms costs
//! the same number of queries as one room, never one query per room.

use std::collections::HashMap;

use sea_orm::entity::prelude::*;
use sea_orm::{Condition, QueryOrder};

use bakawatch_schema::room::DurableRoom;

use super::SqlStoreError;
use super::entities::{playlist_chapter, playlist_item, playlist_segment, room, room_role};
use super::room_rows::{RoomChildren, record_from_rows};

/// Slugs per `IN (...)` query: keeps every statement under the bind limit.
const IN_CHUNK: usize = 400;

/// One durable record with the column revision it was read at.
#[derive(Clone, Debug)]
pub(crate) struct DurableRow {
    pub record: DurableRoom,
    /// The `rooms.revision` fence this record was read at.
    pub revision: i64,
}

/// Every room row matching `condition`, with its children, in slug order.
///
/// `lenient` decides a row that does not decode: `true` skips it with a
/// warning (listings and the sweep keep working around one bad row), `false`
/// fails the whole read (a single-room read must not hide the room).
pub(crate) async fn load_rooms<C: ConnectionTrait>(
    db: &C,
    condition: Condition,
    lenient: bool,
) -> Result<Vec<DurableRow>, SqlStoreError> {
    let rooms = room::Entity::find()
        .filter(condition)
        .order_by_asc(room::Column::Slug)
        .all(db)
        .await?;
    let slugs: Vec<String> = rooms.iter().map(|row| row.slug.clone()).collect();
    let mut children = load_children(db, &slugs).await?;
    let mut out = Vec::with_capacity(rooms.len());
    for row in rooms {
        let kids = children.remove(&row.slug).unwrap_or_default();
        match record_from_rows(&row, &kids) {
            Ok(record) => out.push(DurableRow {
                record,
                revision: row.revision,
            }),
            Err(err) if lenient => {
                tracing::warn!(room_id = %row.slug, %err, "sql rooms: corrupt row, skipping");
            }
            Err(err) => return Err(err),
        }
    }
    Ok(out)
}

/// The child rows of `slugs`, grouped by room, fetched in `IN` chunks.
async fn load_children<C: ConnectionTrait>(
    db: &C,
    slugs: &[String],
) -> Result<HashMap<String, RoomChildren>, SqlStoreError> {
    let mut children: HashMap<String, RoomChildren> = HashMap::new();
    for chunk in slugs.chunks(IN_CHUNK) {
        let ids = chunk.to_vec();
        for row in room_role::Entity::find()
            .filter(room_role::Column::Slug.is_in(ids.clone()))
            .all(db)
            .await?
        {
            children
                .entry(row.slug.clone())
                .or_default()
                .roles
                .push(row);
        }
        for row in playlist_item::Entity::find()
            .filter(playlist_item::Column::Slug.is_in(ids.clone()))
            .order_by_asc(playlist_item::Column::Position)
            .all(db)
            .await?
        {
            children
                .entry(row.slug.clone())
                .or_default()
                .items
                .push(row);
        }
        for row in playlist_chapter::Entity::find()
            .filter(playlist_chapter::Column::Slug.is_in(ids.clone()))
            .order_by_asc(playlist_chapter::Column::Ord)
            .all(db)
            .await?
        {
            children
                .entry(row.slug.clone())
                .or_default()
                .chapters
                .push(row);
        }
        for row in playlist_segment::Entity::find()
            .filter(playlist_segment::Column::Slug.is_in(ids))
            .order_by_asc(playlist_segment::Column::Ord)
            .all(db)
            .await?
        {
            children
                .entry(row.slug.clone())
                .or_default()
                .segments
                .push(row);
        }
    }
    Ok(children)
}

/// The durable record of one room, or `None` when it has no row.
pub(crate) async fn load_room<C: ConnectionTrait>(
    db: &C,
    slug: &str,
) -> Result<Option<DurableRow>, SqlStoreError> {
    let condition = Condition::all().add(room::Column::Slug.eq(slug.to_owned()));
    Ok(load_rooms(db, condition, false).await?.pop())
}
