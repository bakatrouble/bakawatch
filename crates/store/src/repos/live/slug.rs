//! Slug claim, rename, and release on the live record.

use super::LiveRoomsRepo;
use bakawatch_schema::room::RoomState;

use crate::repos::room_record::{encode_resolved, ephemeral_put};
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
    /// claim (the unique slug), then the live half, the resolved items, and
    /// the index follow. A failure after the row is written releases the
    /// claim again, so a failed claim leaves nothing behind.
    pub async fn claim_record(&self, slug: &str, state_json: &str) -> Result<bool, StoreError> {
        let mut state: RoomState = serde_json::from_str(state_json)
            .map_err(|err| StoreError::client_detail("room record", err.to_string()))?;
        state.room_id = slug.to_owned();
        let parts = bakawatch_schema::room::split::split(&state);
        if !self
            .sql
            .insert_durable(&parts.durable)
            .await
            .map_err(|err| map_sql(&err))?
        {
            return Ok(false);
        }
        if let Err(err) = self.write_fresh_live(slug, &parts).await {
            self.undo_claim(slug).await;
            return Err(err);
        }
        if let Err(err) = self.cache.sadd_member(keys::room_index(), slug).await {
            self.undo_claim(slug).await;
            return Err(err);
        }
        Ok(true)
    }

    /// The live half and the non-pending resolved items of a fresh room.
    async fn write_fresh_live(
        &self,
        slug: &str,
        parts: &bakawatch_schema::room::split::SplitRoom,
    ) -> Result<(), StoreError> {
        ephemeral_put(&self.cache, slug, &parts.ephemeral).await?;
        for item in &parts.durable.playlist {
            let Some(resolved) = parts.resolved.get(&item.id) else {
                continue;
            };
            let json = encode_resolved(resolved, &item.source_kind)?;
            if !json.is_empty() {
                self.cache
                    .set(&keys::room_resolved(slug, &item.id), &json)
                    .await?;
            }
        }
        Ok(())
    }

    /// Undo a claim after a later step of the same claim failed. The release
    /// is best effort: its error is logged, and the caller returns the
    /// original error.
    async fn undo_claim(&self, slug: &str) {
        if let Err(err) = self.release_claim(slug).await {
            tracing::error!(error = %err, "room claim: rollback failed; slug may stay claimed");
        }
    }

    /// Release a claim: the identity hash, the live record and the index
    /// entry go first, and the SQL registry row (the claim the next create
    /// checks) goes last. A failure partway keeps the slug claimed, so a new
    /// owner never inherits a stale identity hash.
    ///
    /// # Errors
    ///
    /// A SQL or Valkey failure.
    pub async fn release_claim(&self, slug: &str) -> Result<(), StoreError> {
        self.cache.del(&keys::room_identity(slug)).await?;
        self.cache.release_room_slug(slug).await?;
        self.sql
            .delete_durable(slug)
            .await
            .map_err(|err| map_sql(&err))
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
