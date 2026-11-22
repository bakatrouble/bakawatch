//! Lock, lease, and negative-cache backends over
//! [`KevyStore`](super::super::KevyStore).

use super::*;
use bakasync_media::ytdlp::lease::{LeaseBackend, TRACK_SCRIPT, UNTRACK_SCRIPT};
use bakasync_media::ytdlp::lock::{LockBackend, RELEASE_SCRIPT, RENEW_SCRIPT};
use bakasync_media::ytdlp::neg_cache::NegCacheBackend;
use bakasync_store::valkey::YTDLP_NEG_TTL_SECS;

#[allow(clippy::unused_async_trait_impl)] // in-memory fake of an async store trait; nothing to await.
impl LockBackend for KevyStore {
    type Error = String;
    async fn try_acquire(&self, key: &str, token: &str, ttl_secs: u64) -> Result<bool, String> {
        let ttl = ttl_secs.to_string();
        let got: Option<String> = cv(self.cmd(&["SET", key, token, "EX", &ttl, "NX"])?)?;
        Ok(got.is_some())
    }
    async fn renew(&self, key: &str, token: &str, ttl_secs: u64) -> Result<bool, String> {
        let renewed = self.eval_int(RENEW_SCRIPT, &[key], &[token, &ttl_secs.to_string()])? == 1;
        if renewed {
            self.renews.fetch_add(1, Ordering::SeqCst);
        }
        Ok(renewed)
    }
    async fn release(&self, key: &str, token: &str) -> Result<(), String> {
        self.eval_int(RELEASE_SCRIPT, &[key], &[token])?;
        Ok(())
    }
}
#[allow(clippy::unused_async_trait_impl)] // in-memory fake of an async store trait; nothing to await.
impl LeaseBackend for KevyStore {
    async fn write_lease(&self, key: &str, token: &str, ttl_secs: u64) -> Result<(), String> {
        self.set_ex(key, token, ttl_secs);
        Ok(())
    }
    async fn lease_owner(&self, key: &str) -> Result<Option<String>, String> {
        Ok(self.get(key))
    }
    async fn renew_lease(&self, key: &str, token: &str, ttl_secs: u64) -> Result<bool, String> {
        LockBackend::renew(self, key, token, ttl_secs).await
    }
    async fn release_lease(&self, key: &str, token: &str) -> Result<(), String> {
        LockBackend::release(self, key, token).await
    }
    async fn track_pending(&self, member: &str, set_ttl_secs: u64) -> Result<(), String> {
        let ttl = set_ttl_secs.to_string();
        self.eval_int(
            TRACK_SCRIPT,
            &[keys::ytdlp_pending_resolves()],
            &[member, &ttl],
        )?;
        Ok(())
    }
    async fn untrack_pending(&self, member: &str) -> Result<(), String> {
        self.eval_int(UNTRACK_SCRIPT, &[keys::ytdlp_pending_resolves()], &[member])?;
        Ok(())
    }
    async fn pending_members(&self) -> Result<Vec<String>, String> {
        Ok(self.set_members(keys::ytdlp_pending_resolves()))
    }
}
#[allow(clippy::unused_async_trait_impl)] // in-memory fake of an async store trait; nothing to await.
impl NegCacheBackend for KevyStore {
    type Error = String;
    async fn read_failure(&self, hash: &str) -> Result<Option<String>, String> {
        Ok(self.get(&keys::ytdlp_neg(hash)))
    }
    async fn write_failure(&self, hash: &str, reason: &str) -> Result<(), String> {
        self.set_ex(&keys::ytdlp_neg(hash), reason, YTDLP_NEG_TTL_SECS);
        Ok(())
    }
}
