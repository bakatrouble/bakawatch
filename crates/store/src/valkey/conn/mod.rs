//! Valkey connection: [`Store`] and [`StoreError`].
//!
//! [`Store`] wraps `redis::aio::ConnectionManager`, which multiplexes
//! concurrent commands over one connection and reconnects automatically —
//! that is why no external pool crate is used.
//!
//! String and HASH command families live in [`strings`] and [`hash`].

use std::time::Duration;

use redis::AsyncCommands;
use thiserror::Error;

use super::timeout::with_timeout;

mod hash;
mod strings;

/// TTL for `viewer:{room}:{user}` capability keys.
pub const VIEWER_CAPABILITY_TTL_SECS: u64 = 3600;
/// TTL for `playlist:preview:{id}` keys (15 min).
pub const PLAYLIST_PREVIEW_TTL_SECS: u64 = 900;
/// Sliding TTL for `media:proxy:*` keys (7 d).
/// Single source of truth lives in [`crate::tokens`].
pub use crate::tokens::MEDIA_PROXY_TTL_SECS;
/// TTL for `media:local:block:*` entries (1 h).
pub const LOCAL_BLOCK_TTL_SECS: u64 = 3600;
/// Heartbeat TTL for `app:alive` (15 s).
pub const APP_ALIVE_TTL_SECS: u64 = 15;
/// Stale TTL for `rate:{key}` buckets (5 min).
pub const RATE_BUCKET_STALE_TTL_SECS: u64 = 300;
/// Heartbeat window for `media:ytdlp:lock:*` keys (10–30 s).
pub const YTDLP_LOCK_MIN_TTL_SECS: u64 = 10;
/// Heartbeat window for `media:ytdlp:lock:*` keys (10–30 s).
pub const YTDLP_LOCK_MAX_TTL_SECS: u64 = 30;
/// TTL for `media:ytdlp:neg:{hash}` failure entries (60 s, N02).
pub const YTDLP_NEG_TTL_SECS: u64 = 60;
/// Default bound for one Valkey round trip (`VALKEY_OP_TIMEOUT_MS`).
pub const DEFAULT_OP_TIMEOUT_MS: u64 = 2000;

/// Errors from the Valkey store layer.
#[derive(Debug, Error)]
pub enum StoreError {
    /// URL scheme is not `redis://` or `rediss://`.
    #[error("invalid VALKEY_URL scheme (expected redis:// or rediss://)")]
    InvalidScheme,
    /// The underlying `redis` client or command failed.
    #[error(transparent)]
    Redis(#[from] redis::RedisError),
    /// Bound exceeded; a timed-out script may still have executed server-side.
    #[error("valkey operation '{op}' timed out after {timeout_ms}ms")]
    Timeout { op: &'static str, timeout_ms: u64 },
}

impl StoreError {
    /// Client-side failure with a message (e.g. a corrupt record that
    /// parses as JSON but not as the expected shape). Centralizes the
    /// `redis::RedisError` construction so no other crate names the
    /// `redis` crate: callers report the condition, the store owns the
    /// client type.
    #[must_use]
    pub fn client_msg(msg: &'static str) -> Self {
        Self::Redis(redis::RedisError::from((redis::ErrorKind::Client, msg)))
    }

    /// Client-side failure with a detail string (e.g. a serialization
    /// error message). Same centralization as [`client_msg`](Self::client_msg).
    pub fn client_detail(code: &'static str, detail: impl Into<String>) -> Self {
        Self::Redis(redis::RedisError::from((
            redis::ErrorKind::Client,
            code,
            detail.into(),
        )))
    }
}

/// Valkey-backed store. Cheap to clone; shares one managed connection.
#[derive(Clone, Debug)]
pub struct Store {
    conn: redis::aio::ConnectionManager,
    client: Box<redis::Client>,
    op_timeout: Duration,
    /// Prepended to every key this store sends (`""` in production). Tests
    /// give each test its own prefix so they share one server safely.
    prefix: std::sync::Arc<str>,
}

/// Atomically increment a counter, setting the TTL only on creation
/// (fixed window, not sliding). Used by the login throttle
/// (`auth:fail:*`) so the backoff window does not extend on
/// every failure. Returns the new count.
#[doc(hidden)]
pub const INCR_WITH_TTL_SCRIPT: &str = r#"local n = redis.call("INCR", KEYS[1]); if n == 1 then redis.call("EXPIRE", KEYS[1], ARGV[1]) end; return n"#;

impl Store {
    async fn run<T>(
        &self,
        op: &'static str,
        key: Option<&str>,
        fut: impl Future<Output = Result<T, redis::RedisError>>,
    ) -> Result<T, StoreError> {
        with_timeout(op, key, self.op_timeout, fut).await
    }

    fn conn(&self) -> redis::aio::ConnectionManager {
        self.conn.clone()
    }

    /// Connect to Valkey at `url` (`redis://`/`rediss://`; re-checked here).
    /// `rediss://` uses rustls via the `tokio-rustls-comp` feature.
    pub async fn connect(url: &str) -> Result<Self, StoreError> {
        Self::connect_with_timeout(url, Duration::from_millis(DEFAULT_OP_TIMEOUT_MS)).await
    }

    /// [`connect`] with an explicit per-operation bound (tests, tight SLOs).
    pub async fn connect_with_timeout(url: &str, op_timeout: Duration) -> Result<Self, StoreError> {
        if !url.starts_with("redis://") && !url.starts_with("rediss://") {
            return Err(StoreError::InvalidScheme);
        }
        let client = redis::Client::open(url)?;
        let conn = redis::aio::ConnectionManager::new(client.clone()).await?;
        // Credentials stay out: only the host is logged; the manager
        // reconnects automatically on drops (no hook) and probes surface it.
        tracing::info!("valkey connected");
        Ok(Self {
            conn,
            client: Box::new(client),
            op_timeout,
            prefix: std::sync::Arc::from(""),
        })
    }

    /// The same connection with `prefix` prepended to every key, channel and
    /// script key this store touches. The prefix is invisible to callers: keys
    /// are passed and returned unprefixed. Used by tests for per-test
    /// keyspaces.
    #[must_use]
    pub fn with_key_prefix(&self, prefix: &str) -> Self {
        let mut store = self.clone();
        store.prefix = std::sync::Arc::from(prefix);
        store
    }

    /// `key` with this store's prefix. For the few places that talk to the
    /// pub/sub connection directly (`state_pubsub` subscribers).
    #[must_use]
    pub fn prefixed(&self, key: &str) -> String {
        format!("{}{key}", self.prefix)
    }

    fn pk(&self, key: &str) -> String {
        self.prefixed(key)
    }

    /// A Redlock manager on this store's server, for the per-room commit lock
    /// (`repos::live::lock`). It opens its own connections to the same URL.
    pub(crate) fn lock_manager(&self) -> rslock::LockManager {
        rslock::LockManager::from_clients(vec![(*self.client).clone()])
    }

    /// Liveness probe: `PING` must return `PONG`.
    pub async fn ping(&self) -> Result<(), StoreError> {
        let mut conn = self.conn();
        let pong: String = self
            .run("ping", None, redis::cmd("PING").query_async(&mut conn))
            .await?;
        if pong == "PONG" {
            Ok(())
        } else {
            Err(StoreError::Redis(redis::RedisError::from((
                redis::ErrorKind::Client,
                "unexpected PING reply",
            ))))
        }
    }

    /// Publish `payload` on `channel` (fire-and-forget room-state fan-out).
    /// Callers log a warning on error but never fail the write.
    pub async fn publish(&self, channel: &str, payload: &str) -> Result<(), StoreError> {
        let channel = self.pk(channel);
        self.run(
            "publish",
            Some(channel.as_str()),
            self.conn().publish(channel.as_str(), payload),
        )
        .await
    }

    /// Dedicated pub/sub connection for room-state subscriptions:
    /// one per subscribed room; dropping it releases the subscription.
    /// Separate from the multiplexed [`Store`] command connection because a
    /// subscribed connection cannot run other commands. No per-operation
    /// bound here: this only opens the handle — the blocking SUBSCRIBE
    /// receive loop in `ws::room_cache` is deliberately never timed out.
    pub async fn state_pubsub(&self) -> Result<redis::aio::PubSub, StoreError> {
        Ok(self.client.get_async_pubsub().await?)
    }

    /// Readiness probe for `/api/health` and `/api/ready` (`PING` succeeds).
    pub async fn is_healthy(&self) -> bool {
        self.ping().await.is_ok()
    }

    /// Atomically increment a counter, setting the TTL only on creation
    /// (fixed window, not sliding). Used by the login throttle
    /// (`auth:fail:*`) so the backoff window does not extend on
    /// every failure. Returns the new count.
    pub async fn incr_with_ttl(&self, key: &str, ttl_secs: u64) -> Result<u64, StoreError> {
        let ttl = ttl_secs.to_string();
        self.eval(INCR_WITH_TTL_SCRIPT, &[key], &[ttl.as_str()])
            .await
    }

    /// Run a Lua script atomically (`EVALSHA` first, plain `EVAL` on
    /// `NOSCRIPT`) with `KEYS` and `ARGV`. The first call after a `SCRIPT
    /// FLUSH` (or failover) falls back to `EVAL` once, repopulating the
    /// server cache; later calls send only the SHA.
    /// Shares the per-operation bound; a timed-out script may have executed,
    /// so the write is unknown — never retried here, CAS resolves conflicts.
    pub async fn eval<RV>(
        &self,
        script: &str,
        keys: &[&str],
        args: &[&str],
    ) -> Result<RV, StoreError>
    where
        RV: redis::FromRedisValue,
    {
        let script = format!("local NS = {:?}\n{script}", &*self.prefix);
        let keys: Vec<String> = keys.iter().map(|k| self.pk(k)).collect();
        let key_refs: Vec<&str> = keys.iter().map(String::as_str).collect();
        self.run(
            "eval",
            None,
            eval_on(&mut self.conn(), &script, &key_refs, args),
        )
        .await
    }
}

/// `NOSCRIPT` after a flush/failover: fall back to plain `EVAL`.
fn is_noscript(err: &redis::RedisError) -> bool {
    err.kind() == redis::ErrorKind::Server(redis::ServerErrorKind::NoScript)
}

fn eval_cmd(name: &str, body: &str, keys: &[&str], args: &[&str]) -> redis::Cmd {
    let mut cmd = redis::cmd(name);
    cmd.arg(body).arg(keys.len());
    for key in keys {
        cmd.arg(*key);
    }
    for arg in args {
        cmd.arg(*arg);
    }
    cmd
}

/// Run a Lua script: `EVALSHA` first, plain `EVAL` on `NOSCRIPT` (which
/// repopulates the cache). Generic over the connection for scripted fakes.
pub async fn eval_on<C, RV>(
    conn: &mut C,
    script: &str,
    keys: &[&str],
    args: &[&str],
) -> Result<RV, redis::RedisError>
where
    C: redis::aio::ConnectionLike,
    RV: redis::FromRedisValue,
{
    let sha = redis::Script::new(script).get_hash().to_owned();
    let sha_result: Result<RV, redis::RedisError> = eval_cmd("EVALSHA", &sha, keys, args)
        .query_async(conn)
        .await;
    match sha_result {
        Ok(value) => Ok(value),
        Err(err) if is_noscript(&err) => Ok(eval_cmd("EVAL", script, keys, args)
            .query_async(conn)
            .await?),
        Err(err) => Err(err),
    }
}
