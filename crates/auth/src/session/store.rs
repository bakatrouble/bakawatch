//! `tower-sessions` session store backed by the shared Valkey [`Store`].
//!
//! No off-the-shelf store adapter is used.
//! `tower-sessions-redis-store` speaks to Valkey through `fred`, a second
//! client beside the crate's `redis 1.8.2` `ConnectionManager`. Instead,
//! [`ValkeySessionStore`] implements `tower_sessions::SessionStore` on top
//! of the existing [`Store`] helpers, so sessions share the one managed
//! connection. Records are JSON (`serde_json`); the key TTL tracks the
//! record's `expiry_date`, giving a sliding ~30-day expiry.
//!
//! Valkey is touched only through the `bakawatch-store` `Store` helpers
//! (`session_create_record`, `session_save_record`, `get`, `del`,
//! `session_delete_record`): no raw Valkey/SQL operations live here.

use async_trait::async_trait;
use serde::Deserialize;
use time::OffsetDateTime;
use tower_sessions::{
    SessionStore,
    session::{Id, Record},
    session_store,
};

use crate::session::SESSION_TTL_DAYS;
use bakawatch_store::Store;
use bakawatch_store::valkey::USER_SESSIONS_TTL_SECS;
use bakawatch_store::valkey::keys::{session_record, user_sessions as user_sessions_key};

fn backend_error<E: std::fmt::Display>(err: E) -> session_store::Error {
    session_store::Error::Backend(err.to_string())
}

/// Valkey key for one session record. Sessions are a `tower-sessions`
/// concern with a sliding ~30-day expiry;
/// the format lives in [`session_record`](bakawatch_store::valkey::keys::session_record).
#[must_use]
pub fn session_key(id: &Id) -> String {
    session_record(&id.to_string())
}

/// Typed view of the session-record data for the owner index: only a
/// string `uid` counts. Any other JSON type degrades to `None`, matching
/// the previous `as_str` read.
#[derive(Debug, Deserialize, Default)]
struct SessionUid {
    #[serde(default, deserialize_with = "deserialize_optional_uid_lenient")]
    uid: Option<String>,
}

/// `Some(string)` for JSON strings, `None` for everything else — never an
/// error, so a non-string `uid` degrades to anonymous instead of failing.
fn deserialize_optional_uid_lenient<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let raw = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(raw.and_then(|v| v.as_str().map(str::to_owned)))
}

/// The logged-in uid carried inside a session record, if any.
#[must_use]
pub fn record_uid(record: &Record) -> Option<&str> {
    let raw = record.data.get(crate::session::SESSION_USER_KEY)?;
    // Typed read through the session-data struct; a non-string uid
    // validates to `None` and the record counts as anonymous.
    let single = serde_json::Value::Object(
        [(crate::session::SESSION_USER_KEY.to_owned(), raw.clone())]
            .into_iter()
            .collect(),
    );
    let typed: SessionUid = serde_json::from_value(single).ok()?;
    if typed.uid.is_some() {
        raw.as_str()
    } else {
        None
    }
}

/// Remaining lifetime of a record in seconds, clamped to `[1,
/// SESSION_TTL_DAYS + 1 day]` so clock skew or far-future dates cannot
/// create an immortal key.
#[allow(
    clippy::cast_sign_loss,
    reason = "clamped to [1, N] above; never negative."
)]
#[must_use]
pub fn record_ttl_secs(record: &Record) -> u64 {
    let left = (record.expiry_date - OffsetDateTime::now_utc()).whole_seconds();
    left.clamp(1, (SESSION_TTL_DAYS + 1) * 24 * 3600) as u64
}

/// `tower-sessions` session store backed by the shared [`Store`].
#[derive(Debug, Clone)]
pub struct ValkeySessionStore {
    store: Store,
}

impl ValkeySessionStore {
    /// Wrap the shared Valkey connection for session use.
    #[must_use]
    pub fn new(store: Store) -> Self {
        Self { store }
    }

    /// The underlying store (for tests and the live-Valkey probe).
    #[must_use]
    pub fn store(&self) -> &Store {
        &self.store
    }
}

/// Atomically persist a session record and track it: claim the id
/// (`SETEX` only when absent), then `SADD` the id into the owner's
/// `user:{uid}:sessions` index and refresh that index's TTL — all in one
/// Lua step. `ARGV[3]` is the session id, or empty when the record carries
/// no uid (the index step is skipped but the key slot must still be filled).
/// The script text lives in the store
/// ([`bakawatch_store::store::ops::SESSION_WRITE_SCRIPT`]).
///
/// Atomically overwrite a session record and track it: `SETEX`, then the
/// same conditional index `SADD` + `EXPIRE` as the write script above. The
/// script text lives in the store
/// ([`bakawatch_store::store::ops::SESSION_SAVE_SCRIPT`]).
///
/// Atomically drop a session record and untrack it: `GET` the record, `DEL`
/// it, parse the owner's uid out of the stored JSON, and `SREM` the id
/// from `user:{uid}:sessions` — one round trip. Returns the uid found, or
/// empty when the record was absent or carries none. The script text lives
/// in the store
/// ([`bakawatch_store::store::ops::SESSION_DELETE_SCRIPT`]).

#[async_trait]
impl SessionStore for ValkeySessionStore {
    async fn create(&self, record: &mut Record) -> session_store::Result<()> {
        // `SET NX`-style claim so an id collision gets a fresh id instead
        // of overwriting another session.
        let index_ttl = USER_SESSIONS_TTL_SECS;
        for _ in 0..8 {
            let json = serde_json::to_string(record).map_err(backend_error)?;
            let ttl = record_ttl_secs(record);
            let key = session_key(&record.id);
            let (index, sid) = match record_uid(record) {
                Some(uid) => (user_sessions_key(uid), record.id.to_string()),
                // No uid: the index step is skipped (`sid` empty), so
                // the key slot just needs a harmless placeholder.
                None => (key.clone(), String::new()),
            };
            let claimed = self
                .store
                .sessions
                .create_record(&key, &index, &json, ttl, &sid, index_ttl)
                .await
                .map_err(backend_error)?;
            if claimed {
                tracing::debug!("session created");
                return Ok(());
            }
            record.id = Id::default();
        }
        Err(backend_error("session id collision after retries"))
    }

    async fn save(&self, record: &Record) -> session_store::Result<()> {
        let index_ttl = USER_SESSIONS_TTL_SECS;
        let json = serde_json::to_string(record).map_err(backend_error)?;
        let key = session_key(&record.id);
        let (index, sid) = match record_uid(record) {
            Some(uid) => (user_sessions_key(uid), record.id.to_string()),
            None => (key.clone(), String::new()),
        };
        self.store
            .sessions
            .save_record(
                &key,
                &index,
                &json,
                record_ttl_secs(record),
                &sid,
                index_ttl,
            )
            .await
            .map_err(backend_error)?;
        Ok(())
    }

    async fn load(&self, session_id: &Id) -> session_store::Result<Option<Record>> {
        let key = session_key(session_id);
        let json: Option<String> = self
            .store
            .sessions
            .get_raw(&key)
            .await
            .map_err(backend_error)?;
        let Some(json) = json else {
            return Ok(None);
        };
        let record: Record = serde_json::from_str(&json).map_err(backend_error)?;
        if record.expiry_date <= OffsetDateTime::now_utc() {
            let _ = self.store.sessions.delete_key(&key).await;
            tracing::debug!("session expired");
            return Ok(None);
        }
        Ok(Some(record))
    }

    async fn delete(&self, session_id: &Id) -> session_store::Result<()> {
        // One step: drop the record and its index membership. A missing
        // record still resolves (the DEL below is a no-op for absent keys).
        let key = session_key(session_id);
        let sid = session_id.to_string();
        let _: String = self
            .store
            .sessions
            .delete_record(&key, &sid)
            .await
            .map_err(backend_error)?;
        tracing::debug!("session deleted");
        Ok(())
    }
}
