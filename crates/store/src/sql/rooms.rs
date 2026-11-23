//! Durable room registry on SQL: [`RoomRegistry`] for [`SqlStore`].
//!
//! Registration normalizes the slug exactly like the room-creation path
//! (lowercase, charset, reserved list): the first claim wins, any later
//! claim — including a case variation — reads back `None`. The row carries
//! the durable half of the record (`DurableRoom`) plus the extracted
//! columns the owner listing and the sweep filter need; reads merge the
//! live half from Valkey when the handle is present.

use sea_orm::entity::prelude::*;
use sea_orm::sea_query::Expr;
use sea_orm::{Condition, TransactionTrait};

use super::entities::room;
use super::{SqlStore, SqlStoreError, is_unique_violation};
use crate::store::room_record::{
    durable_insert, durable_list_owned, durable_load, durable_remove, merged,
};
use crate::{LiveRoomState, RenameOutcome, RoomRegistration, RoomRegistry};
use bakasync_domain::slugs::normalize_custom_slug;
use bakasync_domain::state_split::DurableRoom;
use bakasync_schema::room::RoomState;
use bakasync_schema::room::create_room_state;

impl SqlStore {
    /// Merge a durable row with its live half (empty when absent).
    async fn merge_live(&self, record: DurableRoom) -> Result<RoomState, SqlStoreError> {
        let ephemeral = match self.valkey.as_ref() {
            Some(valkey) => {
                crate::store::room_record::ephemeral_load(valkey, &record.room_id).await?
            }
            None => None,
        };
        Ok(merged(record, ephemeral))
    }
}

impl RoomRegistry for SqlStore {
    type Error = SqlStoreError;

    async fn register_room(
        &self,
        reg: RoomRegistration<'_>,
    ) -> Result<Option<RoomState>, Self::Error> {
        let Ok(slug) = normalize_custom_slug(reg.slug) else {
            return Ok(None);
        };
        let mut fresh = create_room_state(&slug, reg.owner_id, reg.owner_kind, reg.now_ms);
        fresh.permanent = reg.permanent;
        fresh.display_name = reg.display_name.map(str::to_owned);
        let (durable, ephemeral) = bakasync_domain::state_split::split(&fresh);
        if !durable_insert(&self.db, &durable, ephemeral.empty_since_ms).await? {
            // The slug is taken: the first claim wins and later claims read
            // back `None` (the caller already holds the winner's record).
            return Ok(None);
        }
        Ok(Some(bakasync_domain::state_split::merge(
            durable, ephemeral,
        )))
    }

    async fn find_room(&self, slug: &str) -> Result<Option<RoomState>, Self::Error> {
        let Ok(slug) = normalize_custom_slug(slug) else {
            return Ok(None);
        };
        let Some(row) = durable_load(&self.db, &slug).await? else {
            return Ok(None);
        };
        Ok(Some(self.merge_live(row.record).await?))
    }

    async fn list_owned_rooms(&self, uid: &str) -> Result<Vec<RoomState>, Self::Error> {
        let mut rooms = Vec::new();
        for record in durable_list_owned(&self.db, uid).await? {
            rooms.push(self.merge_live(record).await?);
        }
        Ok(rooms)
    }

    async fn remove_room(&self, room_id: &str) -> Result<(), Self::Error> {
        let Ok(slug) = normalize_custom_slug(room_id) else {
            return Ok(());
        };
        durable_remove(&self.db, &slug).await
    }

    async fn rename_room(
        &self,
        old_slug: &str,
        new_slug: &str,
        now_ms: i64,
    ) -> Result<RenameOutcome, Self::Error> {
        // One transaction: the row keeps its owner and history, gains the
        // new slug plus permanence, and its durable half already carries the
        // moved record. Slugs normalize like the room-creation path; the
        // primary key stays unique, so a lost claim race surfaces as a
        // violation and the source row is untouched.
        let Ok(old_slug) = normalize_custom_slug(old_slug) else {
            return Ok(RenameOutcome::NotFound);
        };
        let Ok(new_slug) = normalize_custom_slug(new_slug) else {
            return Ok(RenameOutcome::Taken);
        };
        let txn = self.db.begin().await?;
        let old = room::Entity::find_by_id(&old_slug).one(&txn).await?;
        let Some(old) = old else {
            txn.rollback().await?;
            return Ok(RenameOutcome::NotFound);
        };
        if old.slug == new_slug {
            let record: DurableRoom = serde_json::from_str(&old.state_json)?;
            txn.rollback().await?;
            let state = self.merge_live(record).await?;
            return Ok(RenameOutcome::Renamed(state.into()));
        }
        if room::Entity::find_by_id(&new_slug)
            .one(&txn)
            .await?
            .is_some()
        {
            txn.rollback().await?;
            return Ok(RenameOutcome::Taken);
        }
        let mut record: DurableRoom = serde_json::from_str(&old.state_json)?;
        record.room_id = new_slug.clone();
        record.permanent = true;
        record.updated_at = now_ms;
        let state_json = serde_json::to_string(&record)?;
        let updated = room::Entity::update_many()
            .col_expr(room::Column::Slug, Expr::value(new_slug.clone()))
            .col_expr(room::Column::StateJson, Expr::value(state_json))
            .col_expr(room::Column::Permanent, Expr::value(true))
            .col_expr(room::Column::UpdatedAt, Expr::value(now_ms))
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
        txn.commit().await?;
        // The durable row moved; relocate the live key families too.
        if let Some(valkey) = self.valkey.as_ref() {
            move_live_keys(valkey, &old_slug, &new_slug).await?;
        }
        let state = self.merge_live(record).await?;
        Ok(RenameOutcome::Renamed(state.into()))
    }

    async fn sweep_candidates(
        &self,
        empty_older_than_ms: i64,
    ) -> Result<Vec<RoomState>, Self::Error> {
        let rows = room::Entity::find()
            .filter(
                Condition::all()
                    .add(room::Column::EmptySinceMs.is_not_null())
                    .add(room::Column::EmptySinceMs.lte(empty_older_than_ms)),
            )
            .all(&self.db)
            .await?;
        let mut rooms = Vec::new();
        for row in rows {
            let Ok(record) = serde_json::from_str::<DurableRoom>(&row.state_json) else {
                tracing::warn!(room_id = %row.slug, "sql rooms: corrupt state, skipping");
                continue;
            };
            rooms.push(self.merge_live(record).await?);
        }
        Ok(rooms)
    }
}

/// Move a room's live key families from `old_slug` to `new_slug`.
async fn move_live_keys(
    cache: &crate::valkey::Store,
    old_slug: &str,
    new_slug: &str,
) -> Result<(), SqlStoreError> {
    let _: i64 = cache
        .eval(
            crate::valkey::scripts::RENAME_LIVE_KEYS_SCRIPT,
            &[
                crate::valkey::keys::room_state(old_slug).as_str(),
                crate::valkey::keys::room_state(new_slug).as_str(),
                crate::valkey::keys::room_identity(old_slug).as_str(),
                crate::valkey::keys::room_identity(new_slug).as_str(),
                crate::valkey::keys::room_pending_prunes(),
                crate::valkey::keys::playlist_room_previews(old_slug).as_str(),
                crate::valkey::keys::playlist_room_previews(new_slug).as_str(),
                crate::valkey::keys::local_media_room_ids(old_slug).as_str(),
                crate::valkey::keys::local_media_room_ids(new_slug).as_str(),
                crate::valkey::keys::viewer_room_members(old_slug).as_str(),
                crate::valkey::keys::viewer_room_members(new_slug).as_str(),
            ],
            &[old_slug, new_slug],
        )
        .await?;
    Ok(())
}

impl LiveRoomState for SqlStore {
    type Error = SqlStoreError;

    async fn live_room_state(&self, slug: &str) -> Result<Option<RoomState>, Self::Error> {
        self.find_room(slug).await
    }
}
