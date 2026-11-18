//! Valkey connection: [`Store`] and [`StoreError`].
//!
//! [`Store`] wraps `redis::aio::ConnectionManager`, which multiplexes
//! concurrent commands over one connection and reconnects automatically —
//! that is why no external pool crate is used.

use std::time::Duration;

use redis::AsyncCommands;
use thiserror::Error;

use super::timeout::with_timeout;

/// TTL for `viewer:{room}:{user}` capability keys (PLAN §4).
pub const VIEWER_CAPABILITY_TTL_SECS: u64 = 3600;
/// TTL for `playlist:preview:{id}` keys (PLAN §4: 15 min).
pub const PLAYLIST_PREVIEW_TTL_SECS: u64 = 900;
/// Sliding TTL for `media:proxy:*` keys (PLAN §4: 7 d).
pub const MEDIA_PROXY_TTL_SECS: u64 = 7 * 24 * 3600;
/// TTL for `media:local:block:*` entries (PLAN §4: 1 h).
pub const LOCAL_BLOCK_TTL_SECS: u64 = 3600;
/// Heartbeat TTL for `app:alive` (PLAN §4: 15 s).
pub const APP_ALIVE_TTL_SECS: u64 = 15;
/// Stale TTL for `rate:{key}` buckets (PLAN §4: 5 min).
pub const RATE_BUCKET_STALE_TTL_SECS: u64 = 300;
/// Heartbeat window for `media:ytdlp:lock:*` keys (PLAN §4: 10–30 s).
pub const YTDLP_LOCK_MIN_TTL_SECS: u64 = 10;
/// Heartbeat window for `media:ytdlp:lock:*` keys (PLAN §4: 10–30 s).
pub const YTDLP_LOCK_MAX_TTL_SECS: u64 = 30;
/// TTL for `media:ytdlp:neg:{hash}` failure entries (PLAN §4: 60 s, N02).
pub const YTDLP_NEG_TTL_SECS: u64 = 60;
/// Default bound for one Valkey round trip (`VALKEY_OP_TIMEOUT_MS`, SYNC-114).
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

/// Valkey-backed store. Cheap to clone; shares one managed connection.
#[derive(Clone, Debug)]
pub struct Store {
    conn: redis::aio::ConnectionManager,
    client: Box<redis::Client>,
    op_timeout: Duration,
}

/// Atomically increment a counter, setting the TTL only on creation
/// (fixed window, not sliding). Used by the login throttle
/// (`auth:fail:*`, PLAN §4) so the backoff window does not extend on
/// every failure. Returns the new count. Shared by [`Store`] and the
/// in-process `KevyStore` test backend.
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
        })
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

    /// Publish `payload` on `channel` (fire-and-forget room-state fan-out,
    /// SYNC-112). Callers log a warning on error but never fail the write.
    pub async fn publish(&self, channel: &str, payload: &str) -> Result<(), StoreError> {
        self.run(
            "publish",
            Some(channel),
            self.conn().publish(channel, payload),
        )
        .await
    }

    /// Dedicated pub/sub connection for room-state subscriptions (SYNC-112):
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

    /// Read a string value; `None` when the key is absent.
    pub async fn get(&self, key: &str) -> Result<Option<String>, StoreError> {
        self.run("get", Some(key), self.conn().get(key)).await
    }

    /// `true` when a `user:{uid}` account row exists (PLAN §4 accounts
    /// schema). Room ownership resolution uses this: an identity with an
    /// account row is a `user`, otherwise `anonymous`.
    pub async fn account_exists(&self, uid: &str) -> Result<bool, StoreError> {
        let key = crate::store::keys::user(uid);
        let mut c = self.conn();
        self.run("account_exists", Some(key.as_str()), c.exists(key.clone()))
            .await
    }

    /// Write a string value with no expiry, for keys that PLAN §4 keeps
    /// without a TTL (rooms, accounts, audit log, index sets).
    pub async fn set(&self, key: &str, value: &str) -> Result<(), StoreError> {
        self.run("set", Some(key), self.conn().set(key, value))
            .await
    }

    /// Write a string value with a TTL in seconds (`SET EX`), for keys that
    /// PLAN §4 assigns a TTL (viewer capabilities, previews, proxy entries,
    /// throttles, locks, block cache, rate buckets, heartbeats).
    pub async fn set_with_ttl(
        &self,
        key: &str,
        value: &str,
        ttl_secs: u64,
    ) -> Result<(), StoreError> {
        self.run(
            "set_with_ttl",
            Some(key),
            self.conn().set_ex(key, value, ttl_secs),
        )
        .await
    }

    /// Atomically set a key only when it is absent, with a TTL in seconds
    /// (`SET key value EX ttl NX`). Returns `true` when this caller won the
    /// key. Used by the yt-dlp extract lock (`media:ytdlp:lock:{hash}`,
    /// PLAN §4): exactly one contender wins, the rest wait.
    pub async fn set_nx_with_ttl(
        &self,
        key: &str,
        value: &str,
        ttl_secs: u64,
    ) -> Result<bool, StoreError> {
        let mut cmd = redis::cmd("SET");
        cmd.arg(key).arg(value).arg("EX").arg(ttl_secs).arg("NX");
        let set: Option<String> = self
            .run(
                "set_nx_with_ttl",
                Some(key),
                cmd.query_async(&mut self.conn()),
            )
            .await?;
        Ok(set.is_some())
    }

    /// Refresh a sliding TTL (`EXPIRE`); returns `true` when the key exists.
    /// Used by the 7 d sliding proxy entries and the yt-dlp lock heartbeat.
    pub async fn touch(&self, key: &str, ttl_secs: u64) -> Result<bool, StoreError> {
        self.run("touch", Some(key), self.conn().expire(key, ttl_secs as i64))
            .await
    }

    /// Remaining TTL in seconds, or `None` when the key has no TTL or is absent.
    pub async fn ttl(&self, key: &str) -> Result<Option<i64>, StoreError> {
        let secs: i64 = self.run("ttl", Some(key), self.conn().ttl(key)).await?;
        if secs < 0 { Ok(None) } else { Ok(Some(secs)) }
    }

    /// Delete a key; no error when it is already absent.
    pub async fn del(&self, key: &str) -> Result<(), StoreError> {
        self.run("del", Some(key), self.conn().del(key)).await
    }

    /// Atomically increment a counter, setting the TTL only on creation
    /// (fixed window, not sliding). Used by the login throttle
    /// (`auth:fail:*`, PLAN §4) so the backoff window does not extend on
    /// every failure. Returns the new count.
    pub async fn incr_with_ttl(&self, key: &str, ttl_secs: u64) -> Result<u64, StoreError> {
        let ttl = ttl_secs.to_string();
        self.eval(INCR_WITH_TTL_SCRIPT, &[key], &[ttl.as_str()])
            .await
    }

    /// Run a Lua script atomically (`EVALSHA` first, plain `EVAL` on
    /// `NOSCRIPT`) with `KEYS` and `ARGV`. The first call after a `SCRIPT
    /// FLUSH` (or failover) falls back to `EVAL` once, repopulating the
    /// server cache; later calls send only the SHA (slug claim, PLAN §4).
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
        self.run("eval", None, eval_on(&mut self.conn(), script, keys, args))
            .await
    }

    /// Write one field of a HASH key (no TTL). Used for identity hashes
    /// (`room:{id}:identity`, PLAN §4).
    pub async fn hset(&self, key: &str, field: &str, value: &str) -> Result<(), StoreError> {
        self.run("hset", Some(key), self.conn().hset(key, field, value))
            .await
    }

    /// Read one field of a HASH key; `None` when the key or field is absent.
    pub async fn hget(&self, key: &str, field: &str) -> Result<Option<String>, StoreError> {
        self.run("hget", Some(key), self.conn().hget(key, field))
            .await
    }

    /// Read all members of a SET key; empty when the key is absent. Used for
    /// `user:{uid}:identities` (PLAN §4).
    pub async fn smembers(&self, key: &str) -> Result<Vec<String>, StoreError> {
        self.run("smembers", Some(key), self.conn().smembers(key))
            .await
    }

    /// Batched string reads in one round trip: one Lua step that `GET`s
    /// every key. Used for room-state listing (`room:{id}:state` values are
    /// JSON strings), replacing one `GET` per room. Missing keys come back
    /// as `None`, in input order.
    pub async fn mget_many(&self, keys: &[String]) -> Result<Vec<Option<String>>, StoreError> {
        if keys.is_empty() {
            return Ok(Vec::new());
        }
        const SCRIPT: &str = r#"local out = {}
        for i, k in ipairs(KEYS) do out[i] = redis.call("GET", k) end
        return out"#;
        let refs: Vec<&str> = keys.iter().map(String::as_str).collect();
        self.eval(SCRIPT, &refs, &[]).await
    }

    /// Batched HASH reads in one round trip: one Lua step that `HGETALL`s
    /// every key. Used for the admin account listing (`user:{uid}` rows),
    /// replacing one `HGETALL` per account. Each entry is the flat
    /// field/value list, in input order; missing rows come back empty.
    pub async fn hgetall_many(&self, keys: &[String]) -> Result<Vec<Vec<String>>, StoreError> {
        if keys.is_empty() {
            return Ok(Vec::new());
        }
        const SCRIPT: &str = r#"local out = {}
        for i, k in ipairs(KEYS) do out[i] = redis.call("HGETALL", k) end
        return out"#;
        let refs: Vec<&str> = keys.iter().map(String::as_str).collect();
        self.eval(SCRIPT, &refs, &[]).await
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
pub(crate) async fn eval_on<C, RV>(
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

#[cfg(test)]
mod tests {
    use super::*;
    use redis::aio::ConnectionLike;

    /// Fake connection: fails `EVALSHA` with `NOSCRIPT` once, then answers
    /// `7` to everything. Proves [`eval_on`] sends the hash first and
    /// falls back to `EVAL` on `NOSCRIPT`.
    struct NoscriptOnce {
        sha_seen: bool,
        eval_seen: bool,
    }

    impl ConnectionLike for NoscriptOnce {
        fn req_packed_command<'a>(
            &'a mut self,
            cmd: &'a redis::Cmd,
        ) -> redis::RedisFuture<'a, redis::Value> {
            Box::pin(async move {
                let packed = cmd.get_packed_command();
                if packed.windows(7).any(|w| w == b"EVALSHA") {
                    self.sha_seen = true;
                    if !self.eval_seen {
                        return Err(redis::RedisError::from((
                            redis::ErrorKind::Server(redis::ServerErrorKind::NoScript),
                            "NOSCRIPT no script, please use EVAL",
                        )));
                    }
                } else {
                    self.eval_seen = true;
                }
                Ok(redis::Value::Int(7))
            })
        }

        fn req_packed_commands<'a>(
            &'a mut self,
            _pipeline: &'a redis::Pipeline,
            _offset: usize,
            _count: usize,
        ) -> redis::RedisFuture<'a, Vec<redis::Value>> {
            Box::pin(async move { Ok(Vec::new()) })
        }

        fn get_db(&self) -> i64 {
            0
        }
    }

    #[tokio::test]
    async fn eval_falls_back_to_eval_on_noscript() {
        let mut conn = NoscriptOnce {
            sha_seen: false,
            eval_seen: false,
        };
        let value: i64 = eval_on(&mut conn, "return 7", &[], &[])
            .await
            .expect("eval");
        assert_eq!(value, 7);
        assert!(conn.sha_seen, "EVALSHA must be tried first");
        assert!(conn.eval_seen, "NOSCRIPT must fall back to EVAL");
    }
}
