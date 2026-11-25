//! Slug claim, rename, and release on the live record.

use super::LiveRoomsRepo;
use bakawatch_schema::room::RoomState;

use crate::repos::room_record::{durable_insert, durable_remove};
use crate::sql::SqlStoreError;
use crate::valkey::{StoreError, keys};

impl LiveRoomsRepo {
    /// Atomically claim `slug` with its first record. `true` when this
    /// caller won the slug.
    ///
    /// # Errors
    ///
    /// A Valkey failure.
    pub async fn claim_slug(&self, slug: &str, state_json: &str) -> Result<bool, StoreError> {
        self.claim_record(slug, state_json).await
    }

    /// Claim `slug` for a fresh record: the durable row is the exclusive
    /// claim (the unique slug), then the live half and the index follow.
    pub async fn claim_record(&self, slug: &str, state_json: &str) -> Result<bool, StoreError> {
        let state: RoomState = serde_json::from_str(state_json)
            .map_err(|err| StoreError::client_detail("room record", err.to_string()))?;
        let mut state = state;
        state.room_id = slug.to_owned();
        let (durable, ephemeral) = bakawatch_schema::room::split::split(&state);
        if !durable_insert(self.sql.db(), &durable, ephemeral.empty_since_ms)
            .await
            .map_err(|err| map_sql(&err))?
        {
            return Ok(false);
        }
        let ephemeral_json = serde_json::to_string(&ephemeral)
            .map_err(|err| StoreError::client_detail("room live record", err.to_string()))?;
        if let Err(err) = self
            .cache
            .set(&keys::room_state(slug), &ephemeral_json)
            .await
        {
            let _ = durable_remove(self.sql.db(), slug).await;
            return Err(err);
        }
        if let Err(err) = self.cache.sadd_member(keys::room_index(), slug).await {
            let _ = durable_remove(self.sql.db(), slug).await;
            let _ = self.cache.del(&keys::room_state(slug)).await;
            return Err(err);
        }
        Ok(true)
    }

    /// Move the room's Valkey key families to a new slug (the durable row
    /// moves separately through [`crate::repos::RoomsRepo`]).
    ///
    /// # Errors
    ///
    /// A Valkey failure.
    pub async fn rename_record(&self, old_slug: &str, new_slug: &str) -> Result<(), StoreError> {
        let _: i64 = self
            .cache
            .eval(
                crate::valkey::scripts::RENAME_LIVE_KEYS_SCRIPT,
                &[
                    keys::room_state(old_slug).as_str(),
                    keys::room_state(new_slug).as_str(),
                    keys::room_identity(old_slug).as_str(),
                    keys::room_identity(new_slug).as_str(),
                    keys::room_pending_prunes(),
                    keys::playlist_room_previews(old_slug).as_str(),
                    keys::playlist_room_previews(new_slug).as_str(),
                    keys::local_media_room_ids(old_slug).as_str(),
                    keys::local_media_room_ids(new_slug).as_str(),
                    keys::viewer_room_members(old_slug).as_str(),
                    keys::viewer_room_members(new_slug).as_str(),
                ],
                &[old_slug, new_slug],
            )
            .await?;
        // Relocate the per-viewer capability keys the viewer index names.
        let members: Vec<String> = self
            .cache
            .smembers(&keys::viewer_room_members(new_slug))
            .await?;
        for user_id in members {
            let old_key = format!("viewer:{old_slug}:{user_id}");
            let new_key = format!("viewer:{new_slug}:{user_id}");
            if let Some(cap) = self.cache.get(&old_key).await? {
                self.cache.set(&new_key, &cap).await?;
                self.cache.del(&old_key).await?;
            }
        }
        Ok(())
    }

    /// Free a slug: drop it from `room:index` and delete its state record.
    ///
    /// # Errors
    ///
    /// A Valkey failure.
    pub async fn release_slug(&self, slug: &str) -> Result<(), StoreError> {
        durable_remove(self.sql.db(), slug)
            .await
            .map_err(|err| map_sql(&err))?;
        self.cache.release_room_slug(slug).await
    }

    /// Whether `slug` is currently in the room index.
    ///
    /// # Errors
    ///
    /// A Valkey failure.
    pub async fn slug_indexed(&self, slug: &str) -> Result<bool, StoreError> {
        self.cache
            .set_contains(crate::valkey::keys::room_index(), slug)
            .await
    }
}

/// SQL failures surface as store errors on the Valkey-facing claim path.
fn map_sql(err: &SqlStoreError) -> StoreError {
    StoreError::client_detail("room record", err.to_string())
}
