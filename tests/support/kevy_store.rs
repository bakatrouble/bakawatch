//! In-process test backend on kevy (SYNC-119): [`KevyStore`] runs the
//! same commands and Lua scripts as the Valkey store through
//! `KevyCommands::dispatch`, reusing the production script constants from
//! `bakasync-store` and decoding replies with a small local RESP parser
//! (no `redis` crate here: every Valkey operation lives in `crates/store`).
//! No spawned binary, no env vars. Clone shares the keyspace, like the
//! fakes it replaces.
//! Unit tests reach it once through `crate::test_support` (SYNC-188);
//! integration tests through `support::kevy_store`.
//! `kevy` is dev-only so the release library never contains this file.
use async_trait::async_trait;
use bakasync::cli::admin::{
    AUDIT_APPEND_SCRIPT, AdminStore as CliAdminStore, CreateResult, SITE_ROLE_ADMIN,
};
use bakasync_api::routes::rest::account_routes::TRACK_SESSION_SCRIPT;
use bakasync_api::routes::rest::admin_store::AdminBackend;
use bakasync_api::auth::accounts::PasswordStore;
use bakasync_api::auth::accounts::{
    AccountStore, ClaimOutcome, NewAccount, RegisterOutcome, SITE_ROLE_USER, StoredAccount,
    find_account_by_name, register_account,
};
use bakasync_api::auth::oidc_identity::{
    ClaimOidcOutcome, NewOidcAccount, OIDC_IDENTITY_MEMBER, OidcStore,
};
use bakasync_api::auth::oidc_link::{
    LINK_IDENTITY_SCRIPT, LinkOutcome, OidcLinkStore, UNLINK_IDENTITY_SCRIPT, UnlinkOutcome,
};
use bakasync_api::auth::sessions::USER_SESSIONS_TTL_SECS;
use bakasync_api::ratelimit::throttle::ThrottleStore;
use bakasync_media::ytdlp::lease::{LeaseBackend, TRACK_SCRIPT, UNTRACK_SCRIPT};
use bakasync_media::ytdlp::lock::{LockBackend, RELEASE_SCRIPT, RENEW_SCRIPT};
use bakasync_media::ytdlp::neg_cache::NegCacheBackend;
use bakasync_store::accounts::CLAIM_ACCOUNT_SCRIPT;
use bakasync_store::identities::CLAIM_OIDC_SCRIPT;
use bakasync_store::valkey::ops::{SAVE_PREVIEW_SCRIPT, SWEEP_MEDIA_SCRIPT, SWEEP_PREVIEWS_SCRIPT};
use bakasync_store::valkey::{INCR_WITH_TTL_SCRIPT, YTDLP_NEG_TTL_SECS, keys};
use bakasync_ws::realtime::delete_store::DeleteStore;
use bakasync_ws::realtime::identity::verify_secret;
use bakasync_ws::realtime::playlist_preview::PreviewStore;
use bakasync_ws::realtime::state::{OwnerKind, RoomState};
use kevy::{Argv, KevyCommands, KeyspaceStore as KevyKeyspace};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};

/// Minimal RESP value for decoding kevy replies. Local to this test
/// support file: production decoding lives in `crates/store` (the `redis`
/// crate), and this file must not touch Valkey client types.
#[derive(Debug, Clone, PartialEq)]
pub enum Resp {
    /// `$-1` / `*-1` / `_` (missing key, missing field, empty aggregate).
    Nil,
    /// `:` integer.
    Int(i64),
    /// `+` / `$` string (bytes are UTF-8 in every key/value this backend
    /// stores).
    Str(String),
    /// `*` array.
    Array(Vec<Resp>),
}

/// Decode one RESP frame from `reply`; server errors (`-`) become `Err`.
fn parse_resp(reply: &[u8]) -> Result<Resp, String> {
    fn take_line(input: &[u8]) -> Result<(&str, &[u8]), String> {
        let end = input
            .windows(2)
            .position(|w| w == b"\r\n")
            .ok_or_else(|| "kevy: truncated reply".to_owned())?;
        let line =
            std::str::from_utf8(&input[..end]).map_err(|_| "kevy: non-utf8 reply".to_owned())?;
        Ok((line, &input[end + 2..]))
    }
    fn parse_one(input: &[u8]) -> Result<(Resp, &[u8]), String> {
        let (line, rest) = take_line(input)?;
        if line.is_empty() {
            return Err("kevy: empty frame".to_owned());
        }
        let (kind, body) = line.split_at(1);
        match kind {
            "+" => Ok((Resp::Str(body.to_owned()), rest)),
            "-" => Err(format!("kevy: {body}")),
            ":" => body
                .parse::<i64>()
                .map(|n| (Resp::Int(n), rest))
                .map_err(|_| "kevy: bad integer".to_owned()),
            "$" => {
                let len: i64 = body
                    .parse()
                    .map_err(|_| "kevy: bad bulk length".to_owned())?;
                if len < 0 {
                    return Ok((Resp::Nil, rest));
                }
                let len = len as usize;
                if rest.len() < len + 2 {
                    return Err("kevy: truncated bulk".to_owned());
                }
                let text = std::str::from_utf8(&rest[..len])
                    .map_err(|_| "kevy: non-utf8 bulk".to_owned())?
                    .to_owned();
                Ok((Resp::Str(text), &rest[len + 2..]))
            }
            "*" => {
                let len: i64 = body
                    .parse()
                    .map_err(|_| "kevy: bad array length".to_owned())?;
                if len < 0 {
                    return Ok((Resp::Nil, rest));
                }
                let mut items = Vec::with_capacity(len as usize);
                let mut tail = rest;
                for _ in 0..len {
                    let (item, next) = parse_one(tail)?;
                    items.push(item);
                    tail = next;
                }
                Ok((Resp::Array(items), tail))
            }
            _ => Err("kevy: unknown frame".to_owned()),
        }
    }
    let (value, _) = parse_one(reply)?;
    Ok(value)
}

/// Decode a kevy reply into the shape the caller reads (the subset of the
/// `redis` client's conversions this backend relies on).
trait FromResp: Sized {
    fn from_resp(value: Resp) -> Result<Self, String>;
}

impl FromResp for i64 {
    fn from_resp(value: Resp) -> Result<Self, String> {
        match value {
            Resp::Int(n) => Ok(n),
            Resp::Str(s) => s.parse().map_err(|_| "kevy: bad integer".to_owned()),
            Resp::Nil => Err("kevy: nil is not an integer".to_owned()),
            Resp::Array(_) => Err("kevy: array is not an integer".to_owned()),
        }
    }
}

impl FromResp for String {
    fn from_resp(value: Resp) -> Result<Self, String> {
        match value {
            Resp::Str(s) => Ok(s),
            Resp::Int(n) => Ok(n.to_string()),
            Resp::Nil => Err("kevy: nil is not a string".to_owned()),
            Resp::Array(_) => Err("kevy: array is not a string".to_owned()),
        }
    }
}

impl FromResp for Option<String> {
    fn from_resp(value: Resp) -> Result<Self, String> {
        match value {
            Resp::Nil => Ok(None),
            Resp::Str(s) => Ok(Some(s)),
            Resp::Int(n) => Ok(Some(n.to_string())),
            Resp::Array(_) => Err("kevy: array is not a string".to_owned()),
        }
    }
}

impl FromResp for Vec<String> {
    fn from_resp(value: Resp) -> Result<Self, String> {
        match value {
            Resp::Array(items) => items
                .into_iter()
                .map(|item| match item {
                    Resp::Str(s) => Ok(s),
                    Resp::Int(n) => Ok(n.to_string()),
                    Resp::Nil => Err("kevy: nil member".to_owned()),
                    Resp::Array(_) => Err("kevy: nested array".to_owned()),
                })
                .collect(),
            Resp::Nil => Ok(Vec::new()),
            _ => Err("kevy: not an array".to_owned()),
        }
    }
}
#[derive(Debug, Default)]
struct Inner {
    kevy: KevyCommands,
    store: KevyKeyspace,
}
/// In-process backend running the production commands and Lua scripts.
/// Clone shares the keyspace; lock renewals are counted for heartbeats.
#[derive(Clone, Debug, Default)]
pub struct KevyStore {
    inner: Arc<Mutex<Inner>>,
    renews: Arc<AtomicU64>,
}
/// Decode a reply the way the store client does (subset used here).
fn cv<T: FromResp>(value: Resp) -> Result<T, String> {
    T::from_resp(value)
}
impl KevyStore {
    /// One command through in-process dispatch; server errors become `Err`.
    fn cmd(&self, parts: &[&str]) -> Result<Resp, String> {
        let args: Vec<Vec<u8>> = parts.iter().map(|p| p.as_bytes().to_vec()).collect();
        let mut guard = self.inner.lock().expect("kevy lock poisoned");
        let Inner { kevy, store } = &mut *guard;
        let reply = kevy.dispatch(store, &Argv::from(args));
        parse_resp(&reply)
    }
    fn expect(&self, parts: &[&str]) -> Resp {
        self.cmd(parts).unwrap_or_else(|err| panic!("kevy {err}"))
    }
    /// Run Lua exactly like `Store::eval`: `EVAL script nkeys keys... args...`.
    pub fn eval(&self, script: &str, keys: &[&str], args: &[&str]) -> Resp {
        let mut owned = vec!["EVAL".to_owned(), script.to_owned(), keys.len().to_string()];
        owned.extend(keys.iter().chain(args.iter()).map(|s| (*s).to_owned()));
        let refs: Vec<&str> = owned.iter().map(String::as_str).collect();
        self.expect(&refs)
    }
    fn eval_int(&self, script: &str, keys: &[&str], args: &[&str]) -> Result<i64, String> {
        cv(self.eval(script, keys, args))
    }
    fn append_audit(&self, entry_json: &str) -> Result<(), String> {
        self.eval_int(AUDIT_APPEND_SCRIPT, &[keys::audit_admin()], &[entry_json])?;
        Ok(())
    }
    fn session_ids(&self, uid: &str) -> Vec<String> {
        self.set_members(&keys::user_sessions(uid))
    }
    fn session_forget(&self, uid: &str, sid: &str) {
        self.srem(&keys::user_sessions(uid), sid);
    }
    fn set_role(&self, uid: &str, role: &str) {
        self.hset(&keys::user(uid), "site_role", role);
    }
    /// Heartbeat renewals (used by the yt-dlp backend tests in
    /// `tests/ytdlp_backend.rs`, which compile this file through their own
    /// `support` module — not through the lib unit-test include).
    #[allow(dead_code)]
    pub fn renew_count(&self) -> u64 {
        self.renews.load(Ordering::SeqCst)
    }
    pub fn get(&self, key: &str) -> Option<String> {
        cv(self.expect(&["GET", key])).expect("GET")
    }
    pub fn set(&self, key: &str, value: &str) {
        self.expect(&["SET", key, value]);
    }
    pub fn set_ex(&self, key: &str, value: &str, ttl_secs: u64) {
        self.expect(&["SETEX", key, &ttl_secs.to_string(), value]);
    }
    pub fn del(&self, key: &str) {
        self.expect(&["DEL", key]);
    }
    pub fn has_key(&self, key: &str) -> bool {
        cv::<i64>(self.expect(&["EXISTS", key])).expect("EXISTS") == 1
    }
    pub fn hset(&self, key: &str, field: &str, value: &str) {
        self.expect(&["HSET", key, field, value]);
    }
    pub fn hget(&self, key: &str, field: &str) -> Option<String> {
        cv(self.expect(&["HGET", key, field])).expect("HGET")
    }
    pub fn sadd(&self, key: &str, member: &str) {
        self.expect(&["SADD", key, member]);
    }
    pub fn srem(&self, key: &str, member: &str) {
        self.expect(&["SREM", key, member]);
    }
    pub fn set_members(&self, key: &str) -> Vec<String> {
        let mut members: Vec<String> = cv(self.expect(&["SMEMBERS", key])).expect("SMEMBERS");
        members.sort();
        members
    }
    pub fn ttl(&self, key: &str) -> Option<i64> {
        let n: i64 = cv(self.expect(&["TTL", key])).expect("TTL");
        (n >= 0).then_some(n)
    }
    pub fn audit_entries(&self) -> Vec<String> {
        cv(self.expect(&["LRANGE", keys::audit_admin(), "0", "-1"])).expect("LRANGE")
    }
    fn account_row(&self, uid: &str) -> Result<Option<StoredAccount>, String> {
        let key = keys::user(uid);
        let username: Option<String> = cv(self.cmd(&["HGET", &key, "username"])?)?;
        let Some(username) = username else {
            return Ok(None);
        };
        let opt = |field: &str| cv::<Option<String>>(self.cmd(&["HGET", &key, field])?);
        Ok(Some(StoredAccount {
            uid: uid.to_owned(),
            username,
            display_name: opt("displayName")?.filter(|s| !s.is_empty()),
            password_hash: opt("password_hash")?.unwrap_or_default(),
            site_role: opt("site_role")?.unwrap_or_else(|| SITE_ROLE_USER.to_owned()),
            disabled: opt("disabled")?.as_deref() == Some("true"),
            created_at: opt("created_at")?.unwrap_or_default(),
        }))
    }
    fn read_state(&self, ctx: &str, id: &str) -> Option<RoomState> {
        match self.get(&keys::room_state(id)) {
            None => {
                tracing::warn!(room_id = %id, "{ctx}: index entry without state, skipping");
                None
            }
            Some(json) => match serde_json::from_str::<RoomState>(&json) {
                Ok(state) => Some(state),
                Err(err) => {
                    tracing::warn!(room_id = %id, error = %err, "{ctx}: corrupt state, skipping");
                    None
                }
            },
        }
    }
}
impl AccountStore for KevyStore {
    type Error = String;
    async fn claim_account(&self, n: NewAccount<'_>) -> Result<ClaimOutcome, String> {
        let count = self.eval_int(
            CLAIM_ACCOUNT_SCRIPT,
            &[n.name_key, n.user_key, n.identities_key, keys::user_index()],
            &[
                n.uid,
                n.username,
                n.password_hash,
                SITE_ROLE_USER,
                n.created_at,
            ],
        )?;
        Ok(match count {
            1 => ClaimOutcome::Created,
            0 => ClaimOutcome::NameTaken,
            _ => ClaimOutcome::UidCollision,
        })
    }
    async fn lookup_uid(&self, key: &str) -> Result<Option<String>, String> {
        Ok(self.get(key))
    }
    async fn load_account(&self, uid: &str) -> Result<Option<StoredAccount>, String> {
        self.account_row(uid)
    }
}
impl OidcStore for KevyStore {
    async fn lookup_identity(&self, provider: &str, sub: &str) -> Result<Option<String>, String> {
        Ok(self.get(&format!("user:identity:{provider}:{sub}")))
    }
    async fn claim_oidc_account(&self, n: NewOidcAccount<'_>) -> Result<ClaimOidcOutcome, String> {
        let identity_key = format!("user:identity:{}:{}", n.provider, n.subject);
        let count = self.eval_int(
            CLAIM_OIDC_SCRIPT,
            &[
                n.name_key,
                n.user_key,
                n.identities_key,
                identity_key.as_str(),
                keys::user_index(),
            ],
            &[n.uid, n.username, n.created_at, OIDC_IDENTITY_MEMBER],
        )?;
        Ok(match count {
            1 => ClaimOidcOutcome::Created,
            0 => ClaimOidcOutcome::NameTaken,
            -1 => ClaimOidcOutcome::UidCollision,
            _ => ClaimOidcOutcome::IdentityTaken,
        })
    }
    async fn load_identities(&self, uid: &str) -> Result<Vec<String>, String> {
        Ok(self.set_members(&keys::user_identities(uid)))
    }
}
impl OidcLinkStore for KevyStore {
    async fn link_identity(
        &self,
        provider: &str,
        sub: &str,
        uid: &str,
    ) -> Result<LinkOutcome, String> {
        let ids_key = keys::user_identities(uid);
        let id_key = format!("user:identity:{provider}:{sub}");
        let index_key = format!("user:{uid}:oidc");
        let count = self.eval_int(
            LINK_IDENTITY_SCRIPT,
            &[ids_key.as_str(), id_key.as_str(), index_key.as_str()],
            &[OIDC_IDENTITY_MEMBER, uid],
        )?;
        Ok(match count {
            1 => LinkOutcome::Linked,
            0 => LinkOutcome::AlreadyLinked,
            _ => LinkOutcome::Conflict,
        })
    }
    async fn unlink_identity(&self, provider: &str, uid: &str) -> Result<UnlinkOutcome, String> {
        let index_key = format!("user:{uid}:oidc");
        let ids_key = keys::user_identities(uid);
        let prefix = format!("user:identity:{provider}:");
        let count = self.eval_int(
            UNLINK_IDENTITY_SCRIPT,
            &[index_key.as_str(), ids_key.as_str()],
            &[OIDC_IDENTITY_MEMBER, uid, prefix.as_str()],
        )?;
        Ok(if count == 1 {
            UnlinkOutcome::Removed
        } else {
            UnlinkOutcome::NoLink
        })
    }
}
impl PasswordStore for KevyStore {
    async fn set_password_hash(&self, uid: &str, hash: &str) -> Result<(), String> {
        self.hset(&keys::user(uid), "password_hash", hash);
        Ok(())
    }
    async fn track_session(&self, uid: &str, sid: &str) -> Result<(), String> {
        let key = keys::user_sessions(uid);
        let ttl = USER_SESSIONS_TTL_SECS.to_string();
        self.eval_int(TRACK_SESSION_SCRIPT, &[key.as_str()], &[sid, &ttl])?;
        Ok(())
    }
    async fn live_session_ids(&self, uid: &str) -> Result<Vec<String>, String> {
        Ok(self.session_ids(uid))
    }
    async fn forget_session(&self, uid: &str, sid: &str) -> Result<(), String> {
        self.session_forget(uid, sid);
        Ok(())
    }
}
impl ThrottleStore for KevyStore {
    type Error = String;
    async fn fail_count(&self, key: &str) -> Result<u64, String> {
        Ok(self.get(key).and_then(|v| v.parse().ok()).unwrap_or(0))
    }
    async fn fail_ttl(&self, key: &str) -> Result<Option<i64>, String> {
        Ok(self.ttl(key))
    }
    async fn record_fail(&self, key: &str, ttl_secs: u64) -> Result<u64, String> {
        Ok(self
            .eval_int(INCR_WITH_TTL_SCRIPT, &[key], &[&ttl_secs.to_string()])?
            .max(0) as u64)
    }
}
impl CliAdminStore for KevyStore {
    type Error = String;
    async fn find_by_name(&self, username: &str) -> Result<Option<StoredAccount>, String> {
        find_account_by_name(self, username).await
    }
    async fn set_site_role(&self, uid: &str, role: &str) -> Result<(), String> {
        self.set_role(uid, role);
        Ok(())
    }
    async fn create_admin(&self, username: &str, hash: &str) -> Result<CreateResult, String> {
        match register_account(self, username, hash).await? {
            RegisterOutcome::Created { uid } => {
                self.set_role(&uid, SITE_ROLE_ADMIN);
                Ok(CreateResult::Created { uid })
            }
            RegisterOutcome::NameTaken => Ok(CreateResult::NameTaken),
        }
    }
    async fn append_audit(&self, entry_json: &str) -> Result<(), String> {
        self.append_audit(entry_json)
    }
}

include!("kevy_store/store_impls.rs");
