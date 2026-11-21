//! Durable room registry on SQL plus live state in Valkey (SYNC-186).
//!
//! Registration normalizes the slug exactly like the room-creation path:
//! the first claim wins. The SQL row (`id` primary, `slug` unique) is the
//! commit point; the Valkey record under the new id follows, and a failed
//! Valkey write removes the row. Finds do one SQL lookup (slug to id) then
//! Valkey by id. Rename is one SQL transaction on the row; Valkey is not
//! touched. Delete removes Valkey keys by id, then the SQL row. Sweep
//! candidates come from Valkey live state.

use sea_orm::entity::prelude::*;
use sea_orm::{Condition, Set, TransactionTrait};

use super::entities::room;
use super::{SqlStore, SqlStoreError, is_unique_violation};
use crate::realtime::slugs::normalize_custom_slug;
use crate::realtime::state::{OwnerKind, RoomState, create_room_state, public_slug};
use crate::storage::{LiveRoomState, RenameOutcome, RoomRegistration, RoomRegistry};

fn owner_kind_str(kind: OwnerKind) -> &'static str {
    match kind {
        OwnerKind::User => "user",
        OwnerKind::Anonymous => "anonymous",
    }
}

fn parse_owner_kind(raw: &str) -> OwnerKind {
    match raw {
        "user" => OwnerKind::User,
        _ => OwnerKind::Anonymous,
    }
}

/// Minimal live-equivalent state from a SQL row (sql-only backends and
/// fallbacks): empty playlist/participants, empty age from `created_at`.
fn state_from_row(row: &room::Model) -> RoomState {
    let mut state = create_room_state(
        &row.id,
        &row.owner_id,
        parse_owner_kind(&row.owner_kind),
        row.created_at,
    );
    state.slug = row.slug.clone();
    state.permanent = row.permanent;
    state.display_name = row.display_name.clone();
    // Created with no participants: empty from creation (SYNC-160).
    state.empty_since_ms = Some(row.created_at);
    state
}

async fn load_live(
    store: &SqlStore,
    id: &str,
    slug: &str,
) -> Result<Option<RoomState>, SqlStoreError> {
    let Some(valkey) = store.valkey.as_ref() else {
        return Ok(None);
    };
    match valkey.get_room_state(id).await {
        Ok(Some(mut state)) => {
            state.slug = slug.to_owned();
            // SQL is canonical for the index fields; Valkey for the live
            // playlist/presence. Prefer the row's display/permanence so a
            // rename (SQL-only) reads back immediately with no Valkey write.
            Ok(Some(state))
        }
        Ok(None) => Ok(None),
        Err(crate::realtime::store::RoomStoreError::Store(err)) => Err(err.into()),
        Err(crate::realtime::store::RoomStoreError::Json(err)) => Err(SqlStoreError::Json(err)),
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
        let id = crate::auth::accounts::new_uid();
        let mut fresh = create_room_state(&id, reg.owner_id, reg.owner_kind, reg.now_ms);
        fresh.slug = slug.clone();
        fresh.permanent = reg.permanent;
        fresh.display_name = reg.display_name.map(str::to_owned);
        let row = room::ActiveModel {
            id: Set(id.clone()),
            slug: Set(slug.clone()),
            owner_id: Set(reg.owner_id.to_owned()),
            owner_kind: Set(owner_kind_str(reg.owner_kind).to_owned()),
            permanent: Set(reg.permanent),
            display_name: Set(reg.display_name.map(str::to_owned)),
            created_at: Set(reg.now_ms),
        };
        match room::Entity::insert(row).exec(&self.db).await {
            Ok(_) => {}
            Err(err) if is_unique_violation(&err) => return Ok(None),
            Err(err) => return Err(err.into()),
        }
        // Valkey second; a failed write removes the row (commit point is
        // the row insert above).
        if let Some(valkey) = self.valkey.as_ref() {
            let json = serde_json::to_string(&fresh)?;
            let state_key = crate::storage::valkey::keys::room_state(&id);
            let index_key = crate::storage::valkey::keys::room_index().to_owned();
            if valkey
                .eval::<i64>(
                    "if redis.call('EXISTS', KEYS[1]) == 1 then return 0 end redis.call('SET', KEYS[1], ARGV[1]) redis.call('SADD', KEYS[2], ARGV[2]) return 1",
                    &[state_key.as_str(), index_key.as_str()],
                    &[json.as_str(), id.as_str()],
                )
                .await
                .map_err(SqlStoreError::from)?
                != 1
            {
                let _ = room::Entity::delete_by_id(id).exec(&self.db).await;
                return Ok(None);
            }
        }
        Ok(Some(fresh))
    }

    async fn find_room(&self, slug: &str) -> Result<Option<RoomState>, Self::Error> {
        let slug_norm = match normalize_custom_slug(slug) {
            Ok(slug) => slug,
            Err(_) => return Ok(None),
        };
        let Some(row) = room::Entity::find()
            .filter(room::Column::Slug.eq(slug_norm.as_str()))
            .one(&self.db)
            .await?
        else {
            return Ok(None);
        };
        if let Some(live) = load_live(self, &row.id, &row.slug).await? {
            let mut live = live;
            // SQL wins for the index fields (rename is SQL-only).
            live.slug = row.slug.clone();
            live.permanent = row.permanent;
            live.display_name = row.display_name.clone();
            return Ok(Some(live));
        }
        Ok(Some(state_from_row(&row)))
    }

    async fn list_owned_rooms(&self, uid: &str) -> Result<Vec<RoomState>, Self::Error> {
        let rows = room::Entity::find()
            .filter(
                Condition::all()
                    .add(room::Column::OwnerId.eq(uid))
                    .add(room::Column::OwnerKind.eq(owner_kind_str(OwnerKind::User))),
            )
            .all(&self.db)
            .await?;
        let mut out = Vec::with_capacity(rows.len());
        for row in &rows {
            if let Some(live) = load_live(self, &row.id, &row.slug).await? {
                let mut live = live;
                live.slug = row.slug.clone();
                live.permanent = row.permanent;
                live.display_name = row.display_name.clone();
                out.push(live);
            } else {
                out.push(state_from_row(row));
            }
        }
        Ok(out)
    }

    async fn remove_room(&self, id: &str) -> Result<(), Self::Error> {
        // Valkey keys by id first, then the SQL row (SYNC-186).
        if let Some(valkey) = self.valkey.as_ref() {
            use crate::realtime::delete_store::DeleteStore;
            let _ = DeleteStore::remove_from_index(valkey, id).await;
            let _ = DeleteStore::remove_from_pending(valkey, id).await;
            let keys = [
                crate::storage::valkey::keys::room_state(id),
                crate::storage::valkey::keys::room_identity(id),
                crate::storage::valkey::keys::room_presence(id),
            ];
            for key in &keys {
                let _ = valkey.del(key).await;
            }
            // Previews and media via their per-room index sets.
            if let Ok(ids) = DeleteStore::take_room_previews(valkey, id).await {
                for pid in ids {
                    let _ = valkey
                        .del(&crate::storage::valkey::keys::playlist_preview(&pid))
                        .await;
                }
            }
            if let Ok(ids) = DeleteStore::take_room_media(valkey, id).await {
                for mid in ids {
                    let _ = valkey
                        .del(&crate::storage::valkey::keys::local_media(&mid))
                        .await;
                    let _ = valkey
                        .del(&crate::storage::valkey::keys::local_media_blocks(&mid))
                        .await;
                }
            }
        }
        room::Entity::delete_by_id(id.to_owned())
            .exec(&self.db)
            .await?;
        // Also tolerate slug callers (old path passes the slug): delete by
        // slug when the id lookup missed.
        if normalize_custom_slug(id).is_ok() {
            let _ = room::Entity::delete_many()
                .filter(room::Column::Slug.eq(id))
                .exec(&self.db)
                .await;
        }
        Ok(())
    }

    async fn rename_room(
        &self,
        old_slug: &str,
        new_slug: &str,
        _now_ms: i64,
    ) -> Result<RenameOutcome, Self::Error> {
        // One SQL transaction on the row; Valkey is not touched and there is
        // no cross-store reconciliation (SYNC-186). Rename no longer spans
        // two stores: the slug index moves atomically in SQL while the live
        // Valkey record stays under its immutable id.
        let old_slug = match normalize_custom_slug(old_slug) {
            Ok(slug) => slug,
            Err(_) => return Ok(RenameOutcome::NotFound),
        };
        let new_slug = match normalize_custom_slug(new_slug) {
            Ok(slug) => slug,
            Err(_) => return Ok(RenameOutcome::Taken),
        };
        if old_slug == new_slug {
            return Ok(RenameOutcome::Renamed);
        }
        let txn = self.db.begin().await?;
        let Some(old) = room::Entity::find()
            .filter(room::Column::Slug.eq(old_slug.as_str()))
            .one(&txn)
            .await?
        else {
            txn.rollback().await?;
            return Ok(RenameOutcome::NotFound);
        };
        if room::Entity::find()
            .filter(room::Column::Slug.eq(new_slug.as_str()))
            .one(&txn)
            .await?
            .is_some()
        {
            txn.rollback().await?;
            return Ok(RenameOutcome::Taken);
        }
        let mut active: room::ActiveModel = old.into();
        active.slug = Set(new_slug);
        active.permanent = Set(true);
        match active.update(&txn).await {
            Ok(_) => {}
            Err(err) if is_unique_violation(&err) => {
                txn.rollback().await?;
                return Ok(RenameOutcome::Taken);
            }
            Err(err) => {
                txn.rollback().await?;
                return Err(err.into());
            }
        }
        txn.commit().await?;
        Ok(RenameOutcome::Renamed)
    }

    async fn sweep_candidates(
        &self,
        empty_older_than_ms: i64,
    ) -> Result<Vec<RoomState>, Self::Error> {
        // Candidates from Valkey live state (SYNC-186). Without Valkey
        // (sql-only unit tests) fall back to the SQL rows' creation age.
        if let Some(valkey) = self.valkey.as_ref() {
            use crate::rest::admin_store::AdminBackend;
            let states = AdminBackend::list_room_states(valkey)
                .await
                .map_err(SqlStoreError::from)?;
            // Fill each live state's slug from its SQL row (id to slug).
            let mut out = Vec::new();
            for mut state in states {
                if !state
                    .empty_since_ms
                    .is_some_and(|since| since <= empty_older_than_ms)
                {
                    continue;
                }
                if let Some(row) = room::Entity::find_by_id(state.id.clone())
                    .one(&self.db)
                    .await?
                {
                    state.slug = row.slug.clone();
                    // SQL permanence wins (rename is SQL-only).
                    state.permanent = row.permanent;
                    let _ = public_slug(&state);
                    out.push(state);
                }
            }
            return Ok(out);
        }
        Ok(room::Entity::find()
            .filter(
                Condition::all()
                    .add(room::Column::Permanent.eq(false))
                    .add(room::Column::CreatedAt.lte(empty_older_than_ms)),
            )
            .all(&self.db)
            .await?
            .into_iter()
            .map(|row| state_from_row(&row))
            .collect())
    }
}

impl LiveRoomState for SqlStore {
    type Error = SqlStoreError;

    async fn live_room_state(&self, slug: &str) -> Result<Option<RoomState>, Self::Error> {
        // One SQL lookup (slug to id), then Valkey by id.
        let slug_norm = match normalize_custom_slug(slug) {
            Ok(slug) => slug,
            Err(_) => return Ok(None),
        };
        let Some(row) = room::Entity::find()
            .filter(room::Column::Slug.eq(slug_norm.as_str()))
            .one(&self.db)
            .await?
        else {
            return Ok(None);
        };
        if let Some(live) = load_live(self, &row.id, &row.slug).await? {
            let mut live = live;
            live.slug = row.slug.clone();
            live.permanent = row.permanent;
            live.display_name = row.display_name.clone();
            return Ok(Some(live));
        }
        Ok(None)
    }
}
