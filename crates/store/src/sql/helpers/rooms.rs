//! Durable room registry on SQL for [`SqlStore`].
//!
//! The claim path normalizes the slug (lowercase, charset, reserved list) and
//! inserts the room row: the first claim wins, any later claim, including a
//! case variation, is refused. Reads load the durable record in batches and
//! merge the live half and the resolved items from Valkey when the handle is
//! present (see [`crate::repos::room_record`]).

use sea_orm::entity::prelude::*;
use sea_orm::{Condition, DatabaseTransaction, Set};
use time::{Duration, OffsetDateTime};

use super::room_load::DurableRow;
use crate::repos::room_record::load_states;
use crate::repos::rooms::RenameOutcome;
use crate::repos::rooms::normalize_custom_slug;
use crate::sql::entities::{room, room_role};
use crate::sql::{SqlStore, SqlStoreError, is_unique_violation};
use bakawatch_schema::room::split::DurableRoom;
use bakawatch_schema::room::{Role, RoomState};

impl SqlStore {
    /// Durable rows of every room matching `condition`, in slug order. A row
    /// that does not decode is skipped with a warning (listings and the sweep).
    pub(crate) async fn load_durable(
        &self,
        condition: Condition,
    ) -> Result<Vec<DurableRow>, SqlStoreError> {
        Self::load_rooms(&self.db, condition, true).await
    }

    /// Durable row of one room, or `None`.
    pub(crate) async fn load_durable_room(
        &self,
        slug: &str,
    ) -> Result<Option<DurableRow>, SqlStoreError> {
        Self::load_room(&self.db, slug).await
    }

    /// Merge durable rows with their live halves, in order.
    pub(crate) async fn merge_rows(
        &self,
        rows: Vec<DurableRow>,
    ) -> Result<Vec<RoomState>, SqlStoreError> {
        load_states(self.valkey.as_ref(), rows).await
    }

    /// Insert a durable record as a new room. `Ok(false)` when the slug exists.
    pub(crate) async fn insert_durable(&self, record: &DurableRoom) -> Result<bool, SqlStoreError> {
        let txn = self.begin_write().await?;
        let inserted = Self::insert_room(&txn, record).await;
        match inserted {
            Ok(true) => {
                txn.commit().await?;
                Ok(true)
            }
            Ok(false) => {
                txn.rollback().await?;
                Ok(false)
            }
            Err(err) => {
                txn.rollback().await?;
                Err(err)
            }
        }
    }

    /// Open the write transaction one room commit spans. The caller writes
    /// the durable half with [`Self::update_durable_in`], runs the Valkey
    /// script, and commits or rolls back (see `repos::live::cas`).
    pub(crate) async fn begin_room_commit(&self) -> Result<DatabaseTransaction, SqlStoreError> {
        Ok(self.begin_write().await?)
    }

    /// Write the durable half inside `txn`, fenced on `loaded`'s revision.
    /// `Ok(false)` when another writer moved the row first; nothing is written
    /// then.
    pub(crate) async fn update_durable_in(
        &self,
        txn: &DatabaseTransaction,
        loaded: &DurableRow,
        next: &DurableRoom,
    ) -> Result<bool, SqlStoreError> {
        Self::update_room(txn, loaded, next).await
    }

    pub(crate) async fn find_room(&self, slug: &str) -> Result<Option<RoomState>, SqlStoreError> {
        let Ok(slug) = normalize_custom_slug(slug) else {
            return Ok(None);
        };
        let Some(row) = self.load_durable_room(&slug).await? else {
            return Ok(None);
        };
        Ok(self.merge_rows(vec![row]).await?.pop())
    }

    /// Rooms where `uid` holds the owner role: one `room_roles` row per
    /// owner, so a room with several owners is listed for each of them.
    pub(crate) async fn list_owned_rooms(
        &self,
        uid: &str,
    ) -> Result<Vec<RoomState>, SqlStoreError> {
        let slugs: Vec<String> = room_role::Entity::find()
            .filter(room_role::Column::UserId.eq(uid.to_owned()))
            .filter(room_role::Column::Role.eq(Role::Owner))
            .all(&self.db)
            .await?
            .into_iter()
            .map(|row| row.slug)
            .collect();
        let rows = self
            .load_durable(Condition::all().add(room::Column::Slug.is_in(slugs)))
            .await?;
        self.merge_rows(rows).await
    }

    pub(crate) async fn remove_room(&self, room_id: &str) -> Result<(), SqlStoreError> {
        let Ok(slug) = normalize_custom_slug(room_id) else {
            return Ok(());
        };
        self.delete_durable(&slug).await
    }

    /// Delete the room row under exactly `slug` (its children cascade).
    /// Absent rows are ignored.
    pub(crate) async fn delete_durable(&self, slug: &str) -> Result<(), SqlStoreError> {
        let txn = self.begin_write().await?;
        Self::delete_room(&txn, slug).await?;
        txn.commit().await?;
        Ok(())
    }

    pub(crate) async fn rename_room(
        &self,
        old_slug: &str,
        new_slug: &str,
        now: OffsetDateTime,
    ) -> Result<RenameOutcome, SqlStoreError> {
        // One transaction. The slug is the primary key, and the child tables
        // reference it with `ON UPDATE CASCADE`, so one update moves the
        // whole room: roles, items, chapters, and segments follow. A lost
        // claim race surfaces as a unique violation and the source row stays.
        let Ok(old_slug) = normalize_custom_slug(old_slug) else {
            return Ok(RenameOutcome::NotFound);
        };
        let Ok(new_slug) = normalize_custom_slug(new_slug) else {
            return Ok(RenameOutcome::Taken);
        };
        if old_slug == new_slug {
            let Some(row) = self.load_durable_room(&old_slug).await? else {
                return Ok(RenameOutcome::NotFound);
            };
            let state = self.merge_rows(vec![row]).await?.pop();
            return Ok(state.map_or(RenameOutcome::NotFound, |s| {
                RenameOutcome::Renamed(s.into())
            }));
        }
        let txn = self.begin_write().await?;
        let Some(old) = Self::load_room(&txn, &old_slug).await? else {
            txn.rollback().await?;
            return Ok(RenameOutcome::NotFound);
        };
        if Self::load_room(&txn, &new_slug).await?.is_some() {
            txn.rollback().await?;
            return Ok(RenameOutcome::Taken);
        }
        let updated = room::Entity::update_many()
            .set(room::ActiveModel {
                slug: Set(new_slug.clone()),
                permanent: Set(true),
                updated_at: Set(now),
                revision: Set(old.revision.saturating_add(1)),
                ..Default::default()
            })
            .filter(room::Column::Slug.eq(old_slug.clone()))
            .exec(&txn)
            .await;
        let updated = match updated {
            Ok(updated) => updated,
            Err(err) if is_unique_violation(&err) => {
                txn.rollback().await?;
                return Ok(RenameOutcome::Taken);
            }
            Err(err) => {
                txn.rollback().await?;
                return Err(err.into());
            }
        };
        if updated.rows_affected != 1 {
            txn.rollback().await?;
            return Ok(RenameOutcome::NotFound);
        }
        let item_ids: Vec<String> = old
            .record
            .playlist
            .iter()
            .map(|item| item.id.clone())
            .collect();
        txn.commit().await?;
        // The durable rows moved; relocate the live key families too.
        if let Some(valkey) = self.valkey.as_ref() {
            valkey
                .move_live_keys(&old_slug, &new_slug, &item_ids)
                .await?;
        }
        let Some(row) = self.load_durable_room(&new_slug).await? else {
            return Ok(RenameOutcome::NotFound);
        };
        let state = self.merge_rows(vec![row]).await?.pop();
        Ok(state.map_or(RenameOutcome::NotFound, |s| {
            RenameOutcome::Renamed(s.into())
        }))
    }

    /// Rooms empty since at or before `cutoff` (the sweeper's "empty for at
    /// least the TTL" instant, `now - TTL`).
    pub(crate) async fn sweep_candidates(
        &self,
        cutoff: OffsetDateTime,
    ) -> Result<Vec<RoomState>, SqlStoreError> {
        // SQL prefilter, widened by one second. SQLite stores a date-time as
        // RFC 3339 text, and text orders instants only down to the second when
        // the fractions vary in length: `10:00:00Z` sorts after `10:00:00.5Z`.
        // A bound one second past the cutoff lies in a later second than any
        // due value, so the text order cannot drop a due room. The exact
        // comparison below decides; Postgres compares the instants directly.
        let bound = cutoff.saturating_add(Duration::seconds(1));
        let condition = Condition::all()
            .add(room::Column::EmptySince.is_not_null())
            .add(room::Column::EmptySince.lte(bound));
        let due: Vec<DurableRow> = self
            .load_durable(condition)
            .await?
            .into_iter()
            .filter(|row| row.record.empty_since.is_some_and(|since| since <= cutoff))
            .collect();
        self.merge_rows(due).await
    }

    pub(crate) async fn live_room_state(
        &self,
        slug: &str,
    ) -> Result<Option<RoomState>, SqlStoreError> {
        self.find_room(slug).await
    }
}
