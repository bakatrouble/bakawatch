//! Handler-facing seams on SQL: [`PasswordStore`], [`ThrottleStore`], and
//! [`AdminBackend`] for [`SqlStore`].
//!
//! Account and audit halves run on SQL; the ephemeral halves — the login
//! throttle counters, the `user:{uid}:sessions` index, and the room states
//! (canonical in Valkey, mutated live by the socket loop) — delegate to
//! the inner [`Store`]. Room deletion and the throttle hot paths keep
//! their Valkey behavior exactly; only the durable metadata moves.
//!
//! [`PasswordStore`]: crate::auth::account_routes::PasswordStore
//! [`ThrottleStore`]: crate::ratelimit::throttle::ThrottleStore
//! [`AdminBackend`]: crate::routes::admin_store::AdminBackend

use sea_orm::entity::prelude::*;

use super::entities::account;
use super::{SqlStore, SqlStoreError};
use crate::auth::account_routes::PasswordStore;
use crate::auth::accounts::StoredAccount;
use crate::cli::admin::AdminStore as CliAdminStore;
use crate::ratelimit::throttle::{ThrottleSnapshot, ThrottleStore};
use crate::realtime::state::RoomState;
use crate::routes::admin_store::AdminBackend;
use crate::storage::{AccountRepo, RoomRegistry};

impl PasswordStore for SqlStore {
    async fn set_password_hash(&self, uid: &str, hash: &str) -> Result<(), Self::Error> {
        AccountRepo::set_password_hash(self, uid, hash).await
    }

    async fn track_session(&self, uid: &str, sid: &str) -> Result<(), Self::Error> {
        PasswordStore::track_session(self.valkey()?, uid, sid)
            .await
            .map_err(SqlStoreError::from)
    }

    async fn live_session_ids(&self, uid: &str) -> Result<Vec<String>, Self::Error> {
        PasswordStore::live_session_ids(self.valkey()?, uid)
            .await
            .map_err(SqlStoreError::from)
    }

    async fn forget_session(&self, uid: &str, sid: &str) -> Result<(), Self::Error> {
        PasswordStore::forget_session(self.valkey()?, uid, sid)
            .await
            .map_err(SqlStoreError::from)
    }
}

impl ThrottleStore for SqlStore {
    type Error = SqlStoreError;

    async fn fail_count(&self, key: &str) -> Result<u64, Self::Error> {
        ThrottleStore::fail_count(self.valkey()?, key)
            .await
            .map_err(SqlStoreError::from)
    }

    async fn fail_ttl(&self, key: &str) -> Result<Option<i64>, Self::Error> {
        ThrottleStore::fail_ttl(self.valkey()?, key)
            .await
            .map_err(SqlStoreError::from)
    }

    async fn record_fail(&self, key: &str, ttl_secs: u64) -> Result<u64, Self::Error> {
        ThrottleStore::record_fail(self.valkey()?, key, ttl_secs)
            .await
            .map_err(SqlStoreError::from)
    }

    async fn check_both(
        &self,
        ip_key: &str,
        user_key: &str,
    ) -> Result<ThrottleSnapshot, Self::Error> {
        ThrottleStore::check_both(self.valkey()?, ip_key, user_key)
            .await
            .map_err(SqlStoreError::from)
    }

    async fn record_both(
        &self,
        ip_key: &str,
        user_key: &str,
        ttl_secs: u64,
    ) -> Result<(u64, u64), Self::Error> {
        ThrottleStore::record_both(self.valkey()?, ip_key, user_key, ttl_secs)
            .await
            .map_err(SqlStoreError::from)
    }
}

impl AdminBackend for SqlStore {
    async fn list_accounts(&self) -> Result<Vec<StoredAccount>, Self::Error> {
        // Same order as the Valkey scan: lowercase username, then uid.
        let mut rows: Vec<StoredAccount> = account::Entity::find()
            .all(&self.db)
            .await?
            .into_iter()
            .map(|row| StoredAccount {
                uid: row.uid,
                username: row.username,
                display_name: row.display_name.filter(|s| !s.is_empty()),
                password_hash: row.password_hash,
                site_role: row.site_role,
                disabled: row.disabled,
                created_at: row.created_at,
            })
            .collect();
        rows.sort_by(|a, b| {
            a.username
                .to_lowercase()
                .cmp(&b.username.to_lowercase())
                .then(a.uid.cmp(&b.uid))
        });
        Ok(rows)
    }

    async fn set_site_role(&self, uid: &str, role: &str) -> Result<(), Self::Error> {
        CliAdminStore::set_site_role(self, uid, role).await
    }

    async fn set_disabled(&self, uid: &str, disabled: bool) -> Result<(), Self::Error> {
        AccountRepo::set_disabled(self, uid, disabled).await
    }

    async fn live_session_ids(&self, uid: &str) -> Result<Vec<String>, Self::Error> {
        AdminBackend::live_session_ids(self.valkey()?, uid)
            .await
            .map_err(SqlStoreError::from)
    }

    async fn forget_session(&self, uid: &str, sid: &str) -> Result<(), Self::Error> {
        AdminBackend::forget_session(self.valkey()?, uid, sid)
            .await
            .map_err(SqlStoreError::from)
    }

    async fn append_audit(&self, entry_json: &str) -> Result<(), Self::Error> {
        super::audit_log::append_entry(&self.db, entry_json).await
    }

    async fn list_room_states(&self) -> Result<Vec<RoomState>, Self::Error> {
        // Room state is canonical in Valkey (the socket loop mutates it
        // live); the SQL registry only indexes registrations.
        AdminBackend::list_room_states(self.valkey()?)
            .await
            .map_err(SqlStoreError::from)
    }

    async fn list_owned_room_states(&self, uid: &str) -> Result<Vec<RoomState>, Self::Error> {
        // The SQL registry is the canonical owner list (My Rooms reads it
        // through `RoomRegistry`); Valkey keeps no owner index for rooms
        // registered here.
        RoomRegistry::list_owned_rooms(self, uid).await
    }
}
