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
    /// A failure after the row is written releases the claim again, so a
    /// failed claim leaves nothing behind.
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
            self.undo_claim(slug).await;
            return Err(err);
        }
        if let Err(err) = self.cache.sadd_member(keys::room_index(), slug).await {
            self.undo_claim(slug).await;
            return Err(err);
        }
        Ok(true)
    }

    /// Undo a claim after a later step of the same claim failed. The release
    /// is best effort: its error is logged, and the caller returns the
    /// original error.
    async fn undo_claim(&self, slug: &str) {
        if let Err(err) = self.release_claim(slug).await {
            tracing::error!(error = %err, "room claim: rollback failed; slug may stay claimed");
        }
    }

    /// Release a claim: the SQL registry row goes first (it is the claim the
    /// next create checks), then the identity hash, the live record, and the
    /// index entry. A failure partway leaves what the failed step could not
    /// remove, and the next claim of the slug overwrites the live record.
    ///
    /// # Errors
    ///
    /// A SQL or Valkey failure.
    pub async fn release_claim(&self, slug: &str) -> Result<(), StoreError> {
        durable_remove(self.sql.db(), slug)
            .await
            .map_err(|err| map_sql(&err))?;
        self.cache.del(&keys::room_identity(slug)).await?;
        self.cache.release_room_slug(slug).await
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
