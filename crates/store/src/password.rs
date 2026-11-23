//! The per-user session index in Valkey (`user:{uid}:sessions`).
//!
//! The index is ephemeral, so the Valkey [`Store`](crate::valkey::Store) owns
//! it behind inherent helpers: the password change backfill, the session
//! store, and admin revocation all reach it through here. The account repo
//! forwards to it.

/// `SADD` the session id, then refresh the index TTL (best-effort liveness
/// signal; the session record is the source of truth).
#[doc(hidden)]
pub const TRACK_SESSION_SCRIPT: &str = r#"redis.call("SADD", KEYS[1], ARGV[1])
redis.call("EXPIRE", KEYS[1], ARGV[2])
return 1"#;
