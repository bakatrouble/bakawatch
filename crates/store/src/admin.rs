//! Admin backend seam: [`AdminBackend`] plus the Valkey and SQL
//! implementations.
//!
//! Moved from the monolith (SYNC-205 step 4): the trait used to live at
//! `crate::api::rest::admin_store`, its Valkey impl beside it, and its SQL
//! impl in the SQL `meta` module. All three move here together so both
//! backends stop reaching back into the monolith; the monolith re-exports
//! the trait from its original path.
//!
//! [`AdminBackend`] covers the account reads and writes the admin endpoints
//! need behind one trait so handlers run unchanged against [`Store`] and
//! [`SqlStore`]. The audit append delegates to the A06 writer
//! ([`AdminStore`](crate::cli_admin::AdminStore)), not a second one, and
//! revocation deletes through the `user:{uid}:sessions` index shared with
//! the A05 password change.

use crate::valkey::keys::user_sessions;
use bakasync_domain::accounts::{AccountStore, StoredAccount};
use bakasync_domain::identities::OidcStore;
use bakasync_domain::state::{OwnerKind, RoomState};

use crate::cli_admin::AdminStore;
use crate::sql::{SqlStore, SqlStoreError};
use crate::valkey::{Store, keys};
use crate::{AccountRepo, RoomRegistry};

/// Account reads and writes the admin endpoints need. Implemented for
/// [`Store`] (Valkey) and [`SqlStore`] (SQL); tests use a wrapper around
/// the in-process test backend that also
/// records audit entries.
pub trait AdminBackend: AccountStore + OidcStore {
    /// Every account row, sorted by lowercase username then uid.
    fn list_accounts(&self)
    -> impl Future<Output = Result<Vec<StoredAccount>, Self::Error>> + Send;
    /// Overwrite the `site_role` field of `user:{uid}`.
    fn set_site_role(
        &self,
        uid: &str,
        role: &str,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
    /// Overwrite the `disabled` flag of `user:{uid}`.
    fn set_disabled(
        &self,
        uid: &str,
        disabled: bool,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
    /// Live session ids tracked for `uid` (`user:{uid}:sessions`).
    fn live_session_ids(
        &self,
        uid: &str,
    ) -> impl Future<Output = Result<Vec<String>, Self::Error>> + Send;
    /// Drop `sid` from `uid`'s index; no-op when absent.
    fn forget_session(
        &self,
        uid: &str,
        sid: &str,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
    /// Drop every session of `uid` plus the index in one step, returning
    /// the revoked count. The default is `None` (no fast path) and the
    /// caller loops; [`Store`] runs one Lua script.
    fn revoke_sessions_fast(
        &self,
        uid: &str,
    ) -> impl Future<Output = Result<Option<u64>, Self::Error>> + Send {
        async move {
            let _ = uid;
            Ok(None)
        }
    }
    /// Append one JSON entry to `audit:admin` (the A06 writer for [`Store`]).
    fn append_audit(
        &self,
        entry_json: &str,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
    /// Every persisted room state, in no particular order: `SMEMBERS`
    /// `room:index`, then one batched read of the states. Index entries
    /// without a state (or with a corrupt one) are skipped with a warning,
    /// never failing the page; only a Valkey failure itself is an error.
    fn list_room_states(&self) -> impl Future<Output = Result<Vec<RoomState>, Self::Error>> + Send;
    /// Room states owned by `uid` (`ownerKind == user`), in no particular
    /// order: `SMEMBERS user:{uid}:rooms`, then one batched read of those
    /// states. Defaults to filtering [`list_room_states`](Self::list_room_states);
    /// [`Store`] overrides it with the owner index. Stale members (index
    /// entry without a matching user-owned state) are skipped, never an
    /// error.
    fn list_owned_room_states(
        &self,
        uid: &str,
    ) -> impl Future<Output = Result<Vec<RoomState>, Self::Error>> + Send {
        async move {
            Ok(self
                .list_room_states()
                .await?
                .into_iter()
                .filter(|saved| saved.owner_kind == OwnerKind::User && saved.owner_id == uid)
                .collect())
        }
    }
}

/// Build an account row from one flat `HGETALL` field/value list.
/// Returns `None` when the row is gone (empty) or has no username, mirroring
/// [`AccountStore::load_account`]'s `None` for the same cases.
fn stored_account_from_hgetall(uid: &str, flat: &[String]) -> Option<StoredAccount> {
    if flat.is_empty() {
        return None;
    }
    let mut username = None;
    let mut display_name: Option<String> = None;
    let mut password_hash = String::new();
    let mut site_role = bakasync_domain::accounts::SITE_ROLE_USER.to_owned();
    let mut disabled = false;
    let mut created_at = String::new();
    for pair in flat.chunks(2) {
        let (field, value) = (&pair[0], pair.get(1).map_or("", String::as_str));
        match field.as_str() {
            "username" => username = Some(value.to_owned()),
            "displayName" => display_name = (!value.is_empty()).then(|| value.to_owned()),
            "password_hash" => value.clone_into(&mut password_hash),
            "site_role" => value.clone_into(&mut site_role),
            "disabled" => disabled = value == "true",
            "created_at" => value.clone_into(&mut created_at),
            _ => {}
        }
    }
    Some(StoredAccount {
        uid: uid.to_owned(),
        username: username?,
        display_name,
        password_hash,
        site_role,
        disabled,
        created_at,
    })
}

/// Session-revocation sweep: `DEL` every member's `session:{sid}` record,
/// then the index. Stale members cost a no-op `DEL` and still leave.
/// Returns the member count.
#[doc(hidden)]
pub const REVOKE_SESSIONS_SCRIPT: &str = r#"local members = redis.call("SMEMBERS", KEYS[1])
for _, sid in ipairs(members) do
  redis.call("DEL", "session:" .. sid)
end
redis.call("DEL", KEYS[1])
return #members"#;

impl AdminBackend for Store {
    async fn list_accounts(&self) -> Result<Vec<StoredAccount>, Self::Error> {
        // `SMEMBERS user:index`, then one batched `HGETALL` per uid. Uids
        // whose row is gone (or has no username) are skipped, as before.
        let mut uids: Vec<String> = self.smembers(keys::user_index()).await?;
        uids.sort();
        if uids.is_empty() {
            return Ok(Vec::new());
        }
        let user_keys: Vec<String> = uids.iter().map(|uid| keys::user(uid)).collect();
        let raws = self.hgetall_many(&user_keys).await?;
        let mut accounts = Vec::with_capacity(uids.len());
        for (uid, flat) in uids.iter().zip(raws) {
            if let Some(row) = stored_account_from_hgetall(uid, &flat) {
                accounts.push(row);
            }
        }
        accounts.sort_by(|a, b| {
            a.username
                .to_lowercase()
                .cmp(&b.username.to_lowercase())
                .then(a.uid.cmp(&b.uid))
        });
        Ok(accounts)
    }

    async fn set_site_role(&self, uid: &str, role: &str) -> Result<(), Self::Error> {
        self.hset(&keys::user(uid), "site_role", role).await
    }

    async fn set_disabled(&self, uid: &str, disabled: bool) -> Result<(), Self::Error> {
        self.hset(
            &keys::user(uid),
            "disabled",
            if disabled { "true" } else { "false" },
        )
        .await
    }

    async fn live_session_ids(&self, uid: &str) -> Result<Vec<String>, Self::Error> {
        const MEMBERS: &str = r#"return redis.call("SMEMBERS", KEYS[1])"#;
        let key = user_sessions(uid);
        let empty: &[&str] = &[];
        self.eval(MEMBERS, &[key.as_str()], empty).await
    }

    async fn forget_session(&self, uid: &str, sid: &str) -> Result<(), Self::Error> {
        const SREM: &str = r#"redis.call("SREM", KEYS[1], ARGV[1]) return 1"#;
        let key = user_sessions(uid);
        let _: i64 = self.eval(SREM, &[key.as_str()], &[sid]).await?;
        Ok(())
    }

    #[allow(clippy::cast_sign_loss)] // DEL count clamped non-negative above; never negative.
    async fn revoke_sessions_fast(&self, uid: &str) -> Result<Option<u64>, Self::Error> {
        // One round trip: DEL every member's `session:{sid}` record, then
        // the index. Stale members cost a no-op DEL and still leave.
        let key = user_sessions(uid);
        let count: i64 = self
            .eval(REVOKE_SESSIONS_SCRIPT, &[key.as_str()], &[])
            .await?;
        Ok(Some(count.max(0) as u64))
    }

    async fn append_audit(&self, entry_json: &str) -> Result<(), Self::Error> {
        AdminStore::append_audit(self, entry_json).await
    }

    async fn list_room_states(&self) -> Result<Vec<RoomState>, Self::Error> {
        // `SMEMBERS room:index`, then one batched read of the states.
        let mut ids: Vec<String> = self.smembers(keys::room_index()).await?;
        ids.sort();
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let state_keys: Vec<String> = ids.iter().map(|id| keys::room_state(id)).collect();
        let raws = self.mget_many(&state_keys).await?;
        let mut rooms = Vec::with_capacity(ids.len());
        for (id, raw) in ids.iter().zip(raws) {
            match raw {
                None => {
                    tracing::warn!(room_id = %id, "admin rooms: index entry without state, skipping");
                }
                Some(json) => match serde_json::from_str::<RoomState>(&json) {
                    Ok(state) => rooms.push(state),
                    Err(err) => {
                        tracing::warn!(room_id = %id, error = %err, "admin rooms: corrupt state, skipping");
                    }
                },
            }
        }
        Ok(rooms)
    }

    async fn list_owned_room_states(&self, uid: &str) -> Result<Vec<RoomState>, Self::Error> {
        // `SMEMBERS user:{uid}:rooms`, then one batched read of those
        // states. Stale members (entry without a matching user-owned state:
        // deleted rooms, ownership transfers) are filtered out.
        let mut ids: Vec<String> = self.smembers(&keys::user_rooms(uid)).await?;
        ids.sort();
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let state_keys: Vec<String> = ids.iter().map(|id| keys::room_state(id)).collect();
        let raws = self.mget_many(&state_keys).await?;
        let mut rooms = Vec::with_capacity(ids.len());
        for (id, raw) in ids.iter().zip(raws) {
            match raw {
                None => {
                    tracing::warn!(room_id = %id, "my rooms: owner index entry without state, skipping");
                }
                Some(json) => match serde_json::from_str::<RoomState>(&json) {
                    Ok(state) if state.owner_kind == OwnerKind::User && state.owner_id == uid => {
                        rooms.push(state);
                    }
                    Ok(_) => {}
                    Err(err) => {
                        tracing::warn!(room_id = %id, error = %err, "my rooms: corrupt state, skipping");
                    }
                },
            }
        }
        Ok(rooms)
    }
}

impl AdminBackend for SqlStore {
    async fn list_accounts(&self) -> Result<Vec<StoredAccount>, Self::Error> {
        use sea_orm::entity::prelude::*;

        use crate::sql::account;

        // Same order as the Valkey scan: lowercase username, then uid.
        let mut rows: Vec<StoredAccount> = account::Entity::find()
            .all(self.db())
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
        AdminStore::set_site_role(self, uid, role).await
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
        crate::sql::audit_log::append_entry(self.db(), entry_json).await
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

#[cfg(test)]
mod tests {
    use super::*;

    use bakasync_domain::accounts::SITE_ROLE_USER;

    #[test]
    fn hgetall_parse_skips_gone_and_nameless_rows() {
        assert_eq!(stored_account_from_hgetall("u1", &[]), None);
        assert_eq!(
            stored_account_from_hgetall("u1", &["disabled".to_owned(), "false".to_owned()]),
            None
        );
        let row = stored_account_from_hgetall(
            "u1",
            &[
                "username".to_owned(),
                "Amy".to_owned(),
                "disabled".to_owned(),
                "true".to_owned(),
            ],
        )
        .expect("row");
        assert_eq!(row.username, "Amy");
        assert!(row.disabled);
        assert_eq!(row.site_role, SITE_ROLE_USER);
    }
}
