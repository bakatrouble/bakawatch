//! Batched loading of durable room records.
//!
//! The room rows of a filter load first, then the relation loaders fetch the
//! children: roles and playlist items per room, chapters and segments per
//! item. Each hop is one query per chunk (`WHERE ... IN (...)` on the
//! relation's key), so a page of rooms costs the same number of queries as
//! one room, never one query per room.

use std::collections::HashMap;

use sea_orm::entity::prelude::*;
use sea_orm::{Condition, QueryOrder};

use bakawatch_schema::room::DurableRoom;

use super::room_rows::RoomChildren;
use crate::sql::entities::{playlist_chapter, playlist_item, playlist_segment, room, room_role};
use crate::sql::{SqlStore, SqlStoreError};

/// Rows per `IN (...)` query: keeps every statement under the bind limit.
const IN_CHUNK: usize = 400;

/// One durable record with the column revision it was read at.
#[derive(Clone, Debug)]
pub(crate) struct DurableRow {
    pub record: DurableRoom,
    /// The `rooms.revision` fence this record was read at.
    pub revision: i64,
}

/// The chapter and segment rows of `items`, keyed by the item's composite
/// key. Rows arrive in `ord` order within each item.
type ItemChildren<M> = HashMap<(String, String), Vec<M>>;

impl SqlStore {
    /// Every room row matching `condition`, with its children, in slug order.
    ///
    /// `lenient` decides a row that does not decode: `true` skips it with a
    /// warning (listings and the sweep keep working around one bad row), `false`
    /// fails the whole read (a single-room read must not hide the room).
    ///
    /// Generic over [`ConnectionTrait`] so one loader serves both the pool
    /// (`&self.db`) and an open write transaction: `rename_room` reads the old
    /// row inside its `BEGIN IMMEDIATE` transaction, so the revision it bumps
    /// and the item ids whose live keys it moves are the ones that transaction
    /// writes. `LoaderTrait::load_many` carries the same bound, so the children
    /// fetch keeps it in any case.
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
        let mut out = Vec::with_capacity(rooms.len());
        for chunk in rooms.chunks(IN_CHUNK) {
            let mut children = Self::load_children(db, chunk).await?;
            for row in chunk {
                let kids = children.remove(&row.slug).unwrap_or_default();
                match Self::record_from_rows(row, kids) {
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
        }
        Ok(out)
    }

    /// The child rows of `rooms`, grouped by room slug.
    async fn load_children<C: ConnectionTrait>(
        db: &C,
        rooms: &[room::Model],
    ) -> Result<HashMap<String, RoomChildren>, SqlStoreError> {
        let roles = rooms.load_many(room_role::Entity, db).await?;
        let mut items = rooms.load_many(playlist_item::Entity, db).await?;
        for rows in &mut items {
            rows.sort_by_key(|item| item.position);
        }
        let items: Vec<playlist_item::Model> = items.into_iter().flatten().collect();
        let (chapters, segments) = Self::load_item_children(db, &items).await?;
        let mut children: HashMap<String, RoomChildren> = HashMap::with_capacity(rooms.len());
        for (row, roles) in rooms.iter().zip(roles) {
            children.insert(
                row.slug.clone(),
                RoomChildren {
                    roles,
                    ..RoomChildren::default()
                },
            );
        }
        for item in items {
            children
                .entry(item.slug.clone())
                .or_default()
                .items
                .push(item);
        }
        for ((slug, _), rows) in chapters {
            children.entry(slug).or_default().chapters.extend(rows);
        }
        for ((slug, _), rows) in segments {
            children.entry(slug).or_default().segments.extend(rows);
        }
        Ok(children)
    }

    async fn load_item_children<C: ConnectionTrait>(
        db: &C,
        items: &[playlist_item::Model],
    ) -> Result<
        (
            ItemChildren<playlist_chapter::Model>,
            ItemChildren<playlist_segment::Model>,
        ),
        SqlStoreError,
    > {
        let mut chapters: ItemChildren<playlist_chapter::Model> = HashMap::new();
        let mut segments: ItemChildren<playlist_segment::Model> = HashMap::new();
        for chunk in items.chunks(IN_CHUNK) {
            let loaded = chunk.load_many(playlist_chapter::Entity, db).await?;
            for (item, mut rows) in chunk.iter().zip(loaded) {
                rows.sort_by_key(|row| row.ord);
                chapters.insert((item.slug.clone(), item.item_id.clone()), rows);
            }
            let loaded = chunk.load_many(playlist_segment::Entity, db).await?;
            for (item, mut rows) in chunk.iter().zip(loaded) {
                rows.sort_by_key(|row| row.ord);
                segments.insert((item.slug.clone(), item.item_id.clone()), rows);
            }
        }
        Ok((chapters, segments))
    }

    /// The durable record of one room, or `None` when it has no row.
    ///
    /// Generic for the same reason as [`Self::load_rooms`]: `rename_room` is
    /// the caller that reads it inside a transaction.
    pub(crate) async fn load_room<C: ConnectionTrait>(
        db: &C,
        slug: &str,
    ) -> Result<Option<DurableRow>, SqlStoreError> {
        let condition = Condition::all().add(room::Column::Slug.eq(slug.to_owned()));
        Ok(Self::load_rooms(db, condition, false).await?.pop())
    }
}
