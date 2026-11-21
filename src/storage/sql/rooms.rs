//! Durable room registry on SQL: [`RoomRegistry`] for [`SqlStore`].
//!
//! Registration normalizes the slug exactly like the room-creation path
//! (lowercase, charset, reserved list): the first claim wins, any later
//! claim — including a case variation — reads back `None`. `state_json`
//! carries the full record so finds and listings round-trip; the sweep
//! lookup filters on the extracted `empty_since_ms` column.

use sea_orm::entity::prelude::*;
use sea_orm::sea_query::Expr;
use sea_orm::{Condition, Set, TransactionTrait};

use super::entities::room;
use super::{SqlStore, SqlStoreError, is_unique_violation};
use crate::storage::valkey::keys;
use crate::storage::{LiveRoomState, RenameOutcome, RoomRegistration, RoomRegistry};
use bakasync_domain::slugs::normalize_custom_slug;
use bakasync_domain::state::{OwnerKind, RoomState, create_room_state};

fn owner_kind_str(kind: OwnerKind) -> &'static str {
    match kind {
        OwnerKind::User => "user",
        OwnerKind::Anonymous => "anonymous",
    }
}

fn parse_room(row: room::Model) -> Option<RoomState> {
    match serde_json::from_str::<RoomState>(&row.state_json) {
        Ok(state) => Some(state),
        Err(err) => {
            tracing::warn!(room_id = %row.slug, error = %err, "sql rooms: corrupt state, skipping");
            None
        }
    }
}

impl RoomRegistry for SqlStore {
    type Error = SqlStoreError;

    async fn register_room(
        &self,
        reg: RoomRegistration<'_>,
    ) -> Result<Option<RoomState>, Self::Error> {
        let slug = match normalize_custom_slug(reg.slug) {
            Ok(slug) => slug,
            Err(_) => return Ok(None),
        };
        let mut fresh = create_room_state(&slug, reg.owner_id, reg.owner_kind, reg.now_ms);
        fresh.permanent = reg.permanent;
        fresh.display_name = reg.display_name.map(str::to_owned);
        let state_json = serde_json::to_string(&fresh)?;
        let row = room::ActiveModel {
            slug: Set(slug),
            owner_id: Set(reg.owner_id.to_owned()),
            owner_kind: Set(owner_kind_str(reg.owner_kind).to_owned()),
            permanent: Set(reg.permanent),
            display_name: Set(reg.display_name.map(str::to_owned)),
            empty_since_ms: Set(fresh.empty_since_ms),
            state_json: Set(state_json),
            created_at: Set(reg.now_ms),
            updated_at: Set(reg.now_ms),
        };
        match room::Entity::insert(row).exec(&self.db).await {
            Ok(_) => Ok(Some(fresh)),
            Err(err) if is_unique_violation(&err) => Ok(None),
            Err(err) => Err(err.into()),
        }
    }

    async fn find_room(&self, slug: &str) -> Result<Option<RoomState>, Self::Error> {
        let slug = match normalize_custom_slug(slug) {
            Ok(slug) => slug,
            Err(_) => return Ok(None),
        };
        Ok(room::Entity::find_by_id(slug)
            .one(&self.db)
            .await?
            .and_then(parse_room))
    }

    async fn list_owned_rooms(&self, uid: &str) -> Result<Vec<RoomState>, Self::Error> {
        Ok(room::Entity::find()
            .filter(
                Condition::all()
                    .add(room::Column::OwnerId.eq(uid))
                    .add(room::Column::OwnerKind.eq(owner_kind_str(OwnerKind::User))),
            )
            .all(&self.db)
            .await?
            .into_iter()
            .filter_map(parse_room)
            .collect())
    }

    async fn remove_room(&self, room_id: &str) -> Result<(), Self::Error> {
        let slug = match normalize_custom_slug(room_id) {
            Ok(slug) => slug,
            Err(_) => return Ok(()),
        };
        room::Entity::delete_by_id(slug).exec(&self.db).await?;
        Ok(())
    }

    async fn rename_room(
        &self,
        old_slug: &str,
        new_slug: &str,
        now_ms: i64,
    ) -> Result<RenameOutcome, Self::Error> {
        // One transaction: the row keeps its owner and history, gains the
        // new slug plus permanence, and the new `state_json` already
        // carries the moved record. Slugs normalize like the room-creation
        // path; the primary key stays unique, so a lost claim race surfaces
        // as a violation and the old row is untouched.
        let old_slug = match normalize_custom_slug(old_slug) {
            Ok(slug) => slug,
            Err(_) => return Ok(RenameOutcome::NotFound),
        };
        let new_slug = match normalize_custom_slug(new_slug) {
            Ok(slug) => slug,
            Err(_) => return Ok(RenameOutcome::Taken),
        };
        let txn = self.db.begin().await?;
        let old = room::Entity::find_by_id(&old_slug).one(&txn).await?;
        let Some(old) = old else {
            txn.rollback().await?;
            return Ok(RenameOutcome::NotFound);
        };
        if old.slug == new_slug {
            txn.rollback().await?;
            let state: RoomState = serde_json::from_str(&old.state_json)?;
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
        let mut state: RoomState = serde_json::from_str(&old.state_json)?;
        state.room_id = new_slug.clone();
        state.permanent = true;
        state.updated_at = now_ms;
        let state_json = serde_json::to_string(&state)?;
        let updated = room::Entity::update_many()
            .col_expr(room::Column::Slug, Expr::value(new_slug))
            .col_expr(room::Column::StateJson, Expr::value(state_json))
            .col_expr(room::Column::Permanent, Expr::value(true))
            .col_expr(room::Column::UpdatedAt, Expr::value(now_ms))
            .filter(room::Column::Slug.eq(old_slug))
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
        Ok(RenameOutcome::Renamed(state.into()))
    }

    async fn sweep_candidates(
        &self,
        empty_older_than_ms: i64,
    ) -> Result<Vec<RoomState>, Self::Error> {
        Ok(room::Entity::find()
            .filter(
                Condition::all()
                    .add(room::Column::EmptySinceMs.is_not_null())
                    .add(room::Column::EmptySinceMs.lte(empty_older_than_ms)),
            )
            .all(&self.db)
            .await?
            .into_iter()
            .filter_map(parse_room)
            .collect())
    }
}

impl LiveRoomState for SqlStore {
    type Error = SqlStoreError;

    async fn live_room_state(&self, slug: &str) -> Result<Option<RoomState>, Self::Error> {
        // The inner Valkey handle holds the canonical record; without it
        // (unit tests) the caller falls back to the registry row.
        let Some(valkey) = self.valkey.as_ref() else {
            return Ok(None);
        };
        let raw: Option<String> = valkey.get(&keys::room_state(slug)).await?;
        Ok(match raw {
            None => None,
            Some(json) => match serde_json::from_str::<RoomState>(&json) {
                Ok(state) => Some(state),
                Err(err) => {
                    tracing::warn!(room_id = %slug, error = %err, "sql rooms: corrupt state, skipping");
                    return Err(SqlStoreError::Json(err));
                }
            },
        })
    }
}
