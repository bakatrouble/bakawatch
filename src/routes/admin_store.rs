//! Admin backend seam: [`AdminBackend`] plus the Valkey implementation,
//! the audit entry builder, and session revocation (`PLAN.md` §2.10, §4).
//!
//! [`AdminBackend`] covers the account reads and writes the admin endpoints
//! need behind one trait so handlers run unchanged against [`Store`] and the
//! fake test backend. The audit append delegates to the A06 writer
//! ([`AdminStore`](crate::cli::admin::AdminStore)), not a second one, and
//! revocation deletes through the `user:{uid}:sessions` index shared with
//! the A05 password change.

#[cfg(test)]
#[allow(dead_code)]
#[allow(clippy::duplicate_mod)]
#[path = "../../tests/support/kevy_store.rs"]
mod kevy_store;
use tower_sessions::{SessionStore, session::Id};

use super::admin::internal_error;
use crate::auth::accounts::{AccountStore, SITE_ROLE_USER, StoredAccount};
use crate::auth::oidc_identity::OidcStore;
use crate::auth::sessions::user_sessions_key;
use crate::realtime::state::RoomState;
use crate::store::{Store, keys};

/// Account reads and writes the admin endpoints need. Implemented for
/// [`Store`] (Valkey); tests use a wrapper around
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
    /// the revoked count. The default is `None` (no fast path) and
    /// [`revoke_all_sessions`] loops; [`Store`] runs one Lua script.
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
                .filter(|saved| {
                    saved.owner_kind == crate::realtime::state::OwnerKind::User
                        && saved.owner_id == uid
                })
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
    let mut password_hash = String::new();
    let mut site_role = SITE_ROLE_USER.to_owned();
    let mut disabled = false;
    let mut created_at = String::new();
    for pair in flat.chunks(2) {
        let (field, value) = (&pair[0], pair.get(1).map_or("", String::as_str));
        match field.as_str() {
            "username" => username = Some(value.to_owned()),
            "password_hash" => password_hash = value.to_owned(),
            "site_role" => site_role = value.to_owned(),
            "disabled" => disabled = value == "true",
            "created_at" => created_at = value.to_owned(),
            _ => {}
        }
    }
    Some(StoredAccount {
        uid: uid.to_owned(),
        username: username?,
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
        let mut rows = Vec::with_capacity(uids.len());
        for (uid, flat) in uids.iter().zip(raws) {
            if let Some(row) = stored_account_from_hgetall(uid, &flat) {
                rows.push(row);
            }
        }
        rows.sort_by(|a, b| {
            a.username
                .to_lowercase()
                .cmp(&b.username.to_lowercase())
                .then(a.uid.cmp(&b.uid))
        });
        Ok(rows)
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
        let key = user_sessions_key(uid);
        let empty: &[&str] = &[];
        self.eval(MEMBERS, &[key.as_str()], empty).await
    }

    async fn forget_session(&self, uid: &str, sid: &str) -> Result<(), Self::Error> {
        const SREM: &str = r#"redis.call("SREM", KEYS[1], ARGV[1]) return 1"#;
        let key = user_sessions_key(uid);
        let _: i64 = self.eval(SREM, &[key.as_str()], &[sid]).await?;
        Ok(())
    }

    async fn revoke_sessions_fast(&self, uid: &str) -> Result<Option<u64>, Self::Error> {
        // One round trip: DEL every member's `session:{sid}` record, then
        // the index. Stale members cost a no-op DEL and still leave.
        let key = user_sessions_key(uid);
        let count: i64 = self
            .eval(REVOKE_SESSIONS_SCRIPT, &[key.as_str()], &[])
            .await?;
        Ok(Some(count.max(0) as u64))
    }

    async fn append_audit(&self, entry_json: &str) -> Result<(), Self::Error> {
        crate::cli::admin::AdminStore::append_audit(self, entry_json).await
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
                    Ok(state)
                        if state.owner_kind == crate::realtime::state::OwnerKind::User
                            && state.owner_id == uid =>
                    {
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

/// One `audit:admin` JSON entry: the acting admin id, the action, the target
/// uid, and the time (`PLAN.md` §4, same shape as the A06 entries).
#[must_use]
pub fn audit_entry(actor: &str, action: &str, target: &str) -> String {
    serde_json::json!({
        "actor": actor,
        "action": action,
        "target": target,
        "time": crate::cli::admin::now_secs(),
    })
    .to_string()
}

/// Delete every live session record of `uid` and drop the index members.
/// Fast backends ([`AdminBackend::revoke_sessions_fast`]) do it in one
/// round trip; the rest loop: delete each record through `sessions`, then
/// forget it. Unparseable members are index litter: dropped from the set
/// even though no record can be deleted for them.
pub async fn revoke_all_sessions<A: AdminBackend, T: SessionStore>(
    backend: &A,
    sessions: &T,
    uid: &str,
) -> Result<(), Box<axum::response::Response>> {
    if let Some(revoked) = backend
        .revoke_sessions_fast(uid)
        .await
        .map_err(|_| Box::new(internal_error()))?
    {
        tracing::info!(outcome = "revoked", user = %crate::telemetry::redact("userId", uid), revoked = revoked, "sessions revoked");
        return Ok(());
    }
    let live = backend
        .live_session_ids(uid)
        .await
        .map_err(|_| Box::new(internal_error()))?;
    let mut revoked: u64 = 0;
    for sid in live {
        if let Ok(id) = sid.parse::<Id>()
            && sessions.delete(&id).await.is_err()
        {
            return Err(Box::new(internal_error()));
        }
        backend
            .forget_session(uid, &sid)
            .await
            .map_err(|_| Box::new(internal_error()))?;
        revoked = revoked.saturating_add(1);
    }
    tracing::info!(outcome = "revoked", user = %crate::telemetry::redact("userId", uid), revoked = revoked, "sessions revoked");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn owned_record(uid: &str) -> tower_sessions::session::Record {
        let mut data = std::collections::HashMap::new();
        data.insert("uid".to_owned(), serde_json::Value::String(uid.to_owned()));
        tower_sessions::session::Record {
            id: tower_sessions::session::Id::default(),
            data,
            expiry_date: time::OffsetDateTime::now_utc() + time::Duration::days(30),
        }
    }

    use super::kevy_store::KevyStore;
    #[tokio::test]
    async fn revoke_all_sessions_drops_records_and_index() {
        use crate::auth::account_routes::PasswordStore;
        use crate::auth::accounts::{RegisterOutcome, register_account};
        let backend = KevyStore::default();
        let uid = match register_account(&backend, "RevokeMe", "hash")
            .await
            .unwrap()
        {
            RegisterOutcome::Created { uid } => uid,
            RegisterOutcome::NameTaken => panic!("fresh name taken"),
        };
        let sessions = tower_sessions::MemoryStore::default();
        let mut ids = Vec::new();
        for _ in 0..3 {
            let record = owned_record(&uid);
            sessions.save(&record).await.unwrap();
            PasswordStore::track_session(&backend, &uid, &record.id.to_string())
                .await
                .unwrap();
            ids.push(record.id);
        }
        // Index litter (no record behind it) is dropped too.
        PasswordStore::track_session(&backend, &uid, "litter")
            .await
            .unwrap();
        revoke_all_sessions(&backend, &sessions, &uid)
            .await
            .expect("revoke");
        for id in &ids {
            assert!(sessions.load(id).await.unwrap().is_none(), "record gone");
        }
        assert!(
            PasswordStore::live_session_ids(&backend, &uid)
                .await
                .unwrap()
                .is_empty(),
            "index gone"
        );
    }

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
