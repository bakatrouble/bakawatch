//! Valkey [`ViewerStore`](super::viewer::ViewerStore) backend.
//!
//! Split from `viewer.rs` to keep both files under the 400-line cap. Every
//! write maintains the `viewer:{room}:members` index, so room invalidation
//! sweeps the index instead of the keyspace, and the bind-on-first-use step
//! is one atomic Lua script (no GET-then-PUT race).

use super::viewer::{
    ValidateOutcome, ViewerCapability, ViewerError, ViewerStore, hash_viewer_token,
};
use crate::storage::valkey::{Store, keys};

impl ViewerStore for Store {
    async fn viewer_get(
        &self,
        room_id: &str,
        user_id: &str,
    ) -> Result<Option<ViewerCapability>, ViewerError> {
        Ok(self
            .get(&keys::viewer_capability(room_id, user_id))
            .await?
            .and_then(|json| serde_json::from_str(&json).ok()))
    }

    async fn viewer_put(
        &self,
        room_id: &str,
        user_id: &str,
        cap: &ViewerCapability,
        ttl_secs: u64,
    ) -> Result<(), ViewerError> {
        // The capability and its room index membership land together, so a
        // room sweep never misses a stored key.
        const SCRIPT: &str = r#"redis.call("SET", KEYS[1], ARGV[1], "EX", ARGV[2])
redis.call("SADD", KEYS[2], ARGV[3])
return 1"#;
        let json =
            serde_json::to_string(cap).map_err(|e| ViewerError::Unavailable(e.to_string()))?;
        let ttl = ttl_secs.to_string();
        self.eval::<i64>(
            SCRIPT,
            &[
                keys::viewer_capability(room_id, user_id).as_str(),
                keys::viewer_room_members(room_id).as_str(),
            ],
            &[json.as_str(), ttl.as_str(), user_id],
        )
        .await?;
        Ok(())
    }

    async fn viewer_touch(
        &self,
        room_id: &str,
        user_id: &str,
        ttl_secs: u64,
    ) -> Result<(), ViewerError> {
        self.touch(&keys::viewer_capability(room_id, user_id), ttl_secs)
            .await?;
        Ok(())
    }

    async fn viewer_delete(&self, room_id: &str, user_id: &str) -> Result<(), ViewerError> {
        const SCRIPT: &str = r#"redis.call("DEL", KEYS[1])
redis.call("SREM", KEYS[2], ARGV[1])
return 1"#;
        self.eval::<i64>(
            SCRIPT,
            &[
                keys::viewer_capability(room_id, user_id).as_str(),
                keys::viewer_room_members(room_id).as_str(),
            ],
            &[user_id],
        )
        .await?;
        Ok(())
    }

    async fn viewer_delete_room(&self, room_id: &str) -> Result<(), ViewerError> {
        // One round trip: sweep the members index, DEL each capability key
        // it names, then drop the index, without scanning the keyspace.
        const SCRIPT: &str = r#"local members = redis.call("SMEMBERS", KEYS[1])
for _, u in ipairs(members) do
  redis.call("DEL", "viewer:" .. ARGV[1] .. ":" .. u)
end
redis.call("DEL", KEYS[1])
return #members"#;
        self.eval::<i64>(
            SCRIPT,
            &[keys::viewer_room_members(room_id).as_str()],
            &[room_id],
        )
        .await?;
        Ok(())
    }

    async fn viewer_bind(
        &self,
        room_id: &str,
        user_id: &str,
        vt: &str,
        client_ip: &str,
        ttl_secs: u64,
    ) -> Result<ValidateOutcome, ViewerError> {
        // Atomic check-bind-refresh: a concurrent first use loses the bind
        // instead of overwriting it. Returns `{1, bound}` on success,
        // `{0, bound-or-empty}` on token/IP mismatch, `{-1, ""}` when the
        // capability is missing or corrupt.
        const SCRIPT: &str = r#"local cur = redis.call("GET", KEYS[1])
if not cur then return {-1, ""} end
local ok, cap = pcall(cjson.decode, cur)
if not ok or type(cap) ~= "table" then return {-1, ""} end
if cap.token_hash ~= ARGV[1] then return {0, cap.bound_ip or ""} end
local bound = cap.bound_ip or ""
if bound == "" then
  cap.bound_ip = ARGV[2]
  redis.call("SET", KEYS[1], cjson.encode(cap), "EX", ARGV[3])
  return {1, ARGV[2]}
end
if bound ~= ARGV[2] then return {0, bound} end
redis.call("EXPIRE", KEYS[1], ARGV[3])
return {1, bound}"#;
        let ttl = ttl_secs.to_string();
        let (code, _bound): (i32, String) = self
            .eval(
                SCRIPT,
                &[keys::viewer_capability(room_id, user_id).as_str()],
                &[hash_viewer_token(vt).as_str(), client_ip, ttl.as_str()],
            )
            .await?;
        Ok(if code == 1 {
            ValidateOutcome::Valid
        } else {
            ValidateOutcome::Invalid
        })
    }
}

#[cfg(test)]
mod live_tests {
    use super::super::viewer::{
        invalidate_room_viewers, issue_viewer_capability, validate_viewer_capability,
    };
    use super::*;

    async fn live_store(tag: &str) -> (Store, String) {
        let url = std::env::var("VALKEY_TEST_URL")
            .expect("VALKEY_TEST_URL must be set (e.g. redis://127.0.0.1:6399)");
        let store = Store::connect(&url).await.expect("connect to Valkey");
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        (store, format!("t-viewer-{tag}-{stamp}"))
    }

    /// Live-Valkey bind then room sweep: the bind sticks to the first IP,
    /// and deleting one room leaves the other room's caps and index alone.
    /// Ignored by default; run with e.g.:
    /// `VALKEY_TEST_URL=redis://127.0.0.1:PORT cargo test -- --ignored`
    #[ignore = "needs live Valkey: set VALKEY_TEST_URL and run with -- --ignored"]
    #[tokio::test]
    async fn live_valkey_viewer_bind_and_room_sweep() {
        let (store, tag) = live_store("bind").await;
        let (room_a, room_b) = (format!("{tag}-a"), format!("{tag}-b"));
        let vt_a = issue_viewer_capability(&store, &room_a, "u1")
            .await
            .expect("issue");
        let vt_b = issue_viewer_capability(&store, &room_b, "u1")
            .await
            .expect("issue");

        assert_eq!(
            validate_viewer_capability(&store, &room_a, "u1", &vt_a, "10.0.0.7")
                .await
                .expect("bind"),
            ValidateOutcome::Valid
        );
        assert_eq!(
            validate_viewer_capability(&store, &room_a, "u1", &vt_a, "10.0.0.9")
                .await
                .expect("rebind"),
            ValidateOutcome::Invalid,
            "second IP must lose the bind"
        );

        invalidate_room_viewers(&store, &room_a)
            .await
            .expect("sweep");
        assert_eq!(
            validate_viewer_capability(&store, &room_a, "u1", &vt_a, "10.0.0.7")
                .await
                .expect("swept"),
            ValidateOutcome::Invalid
        );
        assert_eq!(
            validate_viewer_capability(&store, &room_b, "u1", &vt_b, "10.0.0.7")
                .await
                .expect("other room"),
            ValidateOutcome::Valid
        );
        assert!(
            store
                .smembers(&keys::viewer_room_members(&room_a))
                .await
                .expect("index a")
                .is_empty()
        );
        assert_eq!(
            store
                .smembers(&keys::viewer_room_members(&room_b))
                .await
                .expect("index b"),
            vec!["u1".to_owned()]
        );
        invalidate_room_viewers(&store, &room_b)
            .await
            .expect("cleanup");
    }
}
