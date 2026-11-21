//! Session storage: a [`SessionStore`] over Valkey plus the cookie setup
//! (`PLAN.md` §2.7–§2.8).
//!
//! Decision (stated per the task): no off-the-shelf store adapter is used.
//! `tower-sessions-redis-store` speaks to Valkey through `fred`, a second
//! client beside the crate's `redis 1.8.2` `ConnectionManager`. Instead,
//! [`ValkeySessionStore`] implements `tower_sessions::SessionStore` on top
//! of the existing [`Store`] helpers, so sessions share the one managed
//! connection. Records are JSON (`serde_json`); the key TTL tracks the
//! record's `expiry_date`, giving the sliding ~30-day expiry from §4.

use std::sync::Arc;

use async_trait::async_trait;
use serde::Deserialize;
use time::OffsetDateTime;
use tower_sessions::{
    Expiry, Session, SessionManagerLayer, SessionStore,
    cookie::SameSite,
    session::{Id, Record},
    session_store,
};

use crate::storage::valkey::Store;

/// Name of the session cookie.
pub const SESSION_COOKIE_NAME: &str = "bakasync_session";
/// Session key in the login payload: the logged-in account uid.
pub const SESSION_USER_KEY: &str = "uid";
/// Sliding session lifetime in days (`PLAN.md` §4: ~30 days).
pub const SESSION_TTL_DAYS: i64 = 30;
/// TTL for the `user:{uid}:sessions` index: the session lifetime plus one
/// day of headroom, refreshed on every session write so a live account's
/// index never expires out from under it.
pub const USER_SESSIONS_TTL_SECS: u64 = 31 * 24 * 3600;

/// Whether the session cookie gets the `Secure` flag (`PLAN.md` §2.7).
/// `Secure` is set whenever `PUBLIC_DOMAIN` points at production https:
/// either an explicit `https://` URL or a bare production domain. It stays
/// off when the domain is unset/empty (localhost dev) or explicitly
/// `http://`, so plain-http dev servers still receive the cookie.
#[must_use]
pub fn cookie_secure(public_domain: Option<&str>) -> bool {
    let Some(domain) = public_domain.map(str::trim).filter(|d| !d.is_empty()) else {
        return false;
    };
    match domain.split_once("://") {
        Some((scheme, _)) => scheme.eq_ignore_ascii_case("https"),
        // A bare domain names the production host (served over TLS).
        None => true,
    }
}

fn backend_error<E: std::fmt::Display>(err: E) -> session_store::Error {
    session_store::Error::Backend(err.to_string())
}

/// Valkey key for one session record. (Kept here, not in
/// `store::keys`: sessions are a `tower-sessions` concern and §4 fixes no
/// exact format, only the sliding ~30-day expiry.)
fn session_key(id: &Id) -> String {
    format!("session:{id}")
}

/// `user:{uid}:sessions` — SET of live session ids for one account
/// (`PLAN.md` §4 sessions index; §2.10 revokes the user's other sessions
/// on password change).
///
/// Written at login: [`ValkeySessionStore::create`] and
/// [`ValkeySessionStore::save`] add the record's id whenever the record
/// carries a uid (see [`SESSION_USER_KEY`]), and refresh the index TTL to
/// [`USER_SESSIONS_TTL_SECS`] on the same Lua step. Pruned on
/// [`ValkeySessionStore::delete`] (the record is loaded, its uid parsed,
/// and its membership dropped in the same step) and by revocation, which
/// `DEL`s every member except the current session and `SREM`s it from the
/// set. Stale members (a record that expired via TTL without an explicit
/// delete) are harmless: revocation `DEL`s a no-op key and still `SREM`s
/// the member, so the set is self-cleaning.
#[must_use]
pub fn user_sessions_key(uid: &str) -> String {
    format!("user:{uid}:sessions")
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
fn record_uid(record: &Record) -> Option<&str> {
    let raw = record.data.get(SESSION_USER_KEY)?;
    // Typed read through the session-data struct; a non-string uid
    // validates to `None` and the record counts as anonymous.
    let single = serde_json::Value::Object(
        [(SESSION_USER_KEY.to_owned(), raw.clone())]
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
fn record_ttl_secs(record: &Record) -> u64 {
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
const SESSION_WRITE_SCRIPT: &str = r#"if redis.call("EXISTS", KEYS[1]) == 1 then return 0 end
redis.call("SETEX", KEYS[1], ARGV[2], ARGV[1])
if ARGV[3] ~= "" then
  redis.call("SADD", KEYS[2], ARGV[3])
  redis.call("EXPIRE", KEYS[2], ARGV[4])
end
return 1"#;

/// Atomically overwrite a session record and track it: `SETEX`, then the
/// same conditional index `SADD` + `EXPIRE` as
/// [`SESSION_WRITE_SCRIPT`]. One round trip.
const SESSION_SAVE_SCRIPT: &str = r#"redis.call("SETEX", KEYS[1], ARGV[2], ARGV[1])
if ARGV[3] ~= "" then
  redis.call("SADD", KEYS[2], ARGV[3])
  redis.call("EXPIRE", KEYS[2], ARGV[4])
end
return 1"#;

/// Atomically drop a session record and untrack it: `GET` the record, `DEL`
/// it, parse the owner's uid out of the stored JSON, and `SREM` the id
/// from `user:{uid}:sessions` — one round trip. Returns the uid found, or
/// empty when the record was absent or carries none.
const SESSION_DELETE_SCRIPT: &str = r#"local cur = redis.call("GET", KEYS[1])
redis.call("DEL", KEYS[1])
local uid = ""
if cur then
  local ok, rec = pcall(cjson.decode, cur)
  if ok and type(rec) == "table" and type(rec.data) == "table" and type(rec.data.uid) == "string" then
    uid = rec.data.uid
  end
end
if uid ~= "" then
  redis.call("SREM", "user:" .. uid .. ":sessions", ARGV[1])
end
return uid"#;

#[async_trait]
impl SessionStore for ValkeySessionStore {
    async fn create(&self, record: &mut Record) -> session_store::Result<()> {
        // `SET NX`-style claim so an id collision gets a fresh id instead
        // of overwriting another session.
        let index_ttl = USER_SESSIONS_TTL_SECS.to_string();
        for _ in 0..8 {
            let json = serde_json::to_string(record).map_err(backend_error)?;
            let ttl = record_ttl_secs(record).to_string();
            let key = session_key(&record.id);
            let (index, sid) = match record_uid(record) {
                Some(uid) => (user_sessions_key(uid), record.id.to_string()),
                // No uid: the index step is skipped (`ARGV[3] == ""`), so
                // the key slot just needs a harmless placeholder.
                None => (key.clone(), String::new()),
            };
            let claimed: i64 = self
                .store
                .eval(
                    SESSION_WRITE_SCRIPT,
                    &[key.as_str(), index.as_str()],
                    &[
                        json.as_str(),
                        ttl.as_str(),
                        sid.as_str(),
                        index_ttl.as_str(),
                    ],
                )
                .await
                .map_err(backend_error)?;
            if claimed == 1 {
                tracing::debug!("session created");
                return Ok(());
            }
            record.id = Id::default();
        }
        Err(backend_error("session id collision after retries"))
    }

    async fn save(&self, record: &Record) -> session_store::Result<()> {
        let index_ttl = USER_SESSIONS_TTL_SECS.to_string();
        let json = serde_json::to_string(record).map_err(backend_error)?;
        let key = session_key(&record.id);
        let (index, sid) = match record_uid(record) {
            Some(uid) => (user_sessions_key(uid), record.id.to_string()),
            None => (key.clone(), String::new()),
        };
        self.store
            .eval::<i64>(
                SESSION_SAVE_SCRIPT,
                &[key.as_str(), index.as_str()],
                &[
                    json.as_str(),
                    record_ttl_secs(record).to_string().as_str(),
                    sid.as_str(),
                    index_ttl.as_str(),
                ],
            )
            .await
            .map_err(backend_error)?;
        Ok(())
    }

    async fn load(&self, session_id: &Id) -> session_store::Result<Option<Record>> {
        let key = session_key(session_id);
        let json: Option<String> = self.store.get(&key).await.map_err(backend_error)?;
        let Some(json) = json else {
            return Ok(None);
        };
        let record: Record = serde_json::from_str(&json).map_err(backend_error)?;
        if record.expiry_date <= OffsetDateTime::now_utc() {
            let _ = self.store.del(&key).await;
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
            .eval(SESSION_DELETE_SCRIPT, &[key.as_str()], &[sid.as_str()])
            .await
            .map_err(backend_error)?;
        tracing::debug!("session deleted");
        Ok(())
    }
}

/// Build the session middleware layer: `HttpOnly`, `SameSite=Lax`,
/// `Secure` per [`cookie_secure`], sliding expiry of [`SESSION_TTL_DAYS`].
pub fn session_layer(
    store: &Store,
    public_domain: Option<&str>,
) -> SessionManagerLayer<ValkeySessionStore> {
    SessionManagerLayer::new(ValkeySessionStore::new(store.clone()))
        .with_name(SESSION_COOKIE_NAME)
        .with_http_only(true)
        .with_same_site(SameSite::Lax)
        .with_secure(cookie_secure(public_domain))
        .with_expiry(Expiry::OnInactivity(time::Duration::days(SESSION_TTL_DAYS)))
}

/// Session type used in tests: any [`SessionStore`] works with [`Session`].
pub fn test_session<S: SessionStore>(store: S) -> Session {
    Session::new(None, Arc::new(store), None)
}

/// Record the logged-in uid in the session (called after register/login).
/// The session id is cycled first so a pre-login id cannot be reused.
pub async fn login_session(
    session: &Session,
    uid: &str,
) -> Result<(), tower_sessions::session::Error> {
    session.cycle_id().await?;
    session.insert(SESSION_USER_KEY, uid).await?;
    Ok(())
}

/// The logged-in uid, or `None` for anonymous requests.
pub async fn session_user(session: &Session) -> Option<String> {
    session.get::<String>(SESSION_USER_KEY).await.ok().flatten()
}

/// Destroy the session: the record is removed from Valkey and the cookie
/// is cleared on the response.
pub async fn destroy_session(session: &Session) -> Result<(), tower_sessions::session::Error> {
    session.delete().await
}
#[cfg(test)]
#[path = "sessions_tests.rs"]
mod tests;
