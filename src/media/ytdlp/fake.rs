//! In-memory fakes for the yt-dlp store seams: no Valkey. Clone shares
//! state. String entries honor TTLs (checked on read); renewals are
//! counted so heartbeat tests can assert ticks and silence after drop.
//!
//! One [`FakeKv`] implements [`LockBackend`](super::lock::LockBackend),
//! [`LeaseBackend`](super::lease::LeaseBackend), and
//! [`NegCacheBackend`](super::neg_cache::NegCacheBackend), so the lock,
//! lease, reclaim, and negative-cache tests share a single fake.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::lease::LeaseBackend;
use super::lock::LockBackend;
use super::neg_cache::NegCacheBackend;
use crate::store::{YTDLP_NEG_TTL_SECS, keys};

/// In-memory [`LockBackend`] + [`LeaseBackend`] + [`NegCacheBackend`]
/// for tests: no Valkey. Clone shares state.
#[derive(Debug, Clone, Default)]
pub struct FakeKv {
    inner: Arc<Mutex<FakeInner>>,
    renews: Arc<AtomicU64>,
}

#[derive(Debug, Default)]
struct FakeInner {
    strings: HashMap<String, (String, Option<Instant>)>,
    sets: HashMap<String, HashSet<String>>,
    last_set_ttl_secs: u64,
}

impl FakeKv {
    fn live(strings: &HashMap<String, (String, Option<Instant>)>, key: &str) -> bool {
        strings
            .get(key)
            .is_some_and(|(_, expiry)| expiry.is_none_or(|expiry| expiry > Instant::now()))
    }

    /// Write a string entry; `None` TTL means no expiry. Test seeding and
    /// the lease take-over write share this.
    pub fn put_string(&self, key: &str, value: &str, ttl_secs: Option<u64>) {
        self.inner.lock().expect("fake kv poisoned").strings.insert(
            key.to_owned(),
            (
                value.to_owned(),
                ttl_secs.map(|ttl| Instant::now() + Duration::from_secs(ttl)),
            ),
        );
    }

    /// Read a string entry; expired entries read as absent.
    pub fn get_string(&self, key: &str) -> Option<String> {
        let inner = self.inner.lock().expect("fake kv poisoned");
        inner
            .strings
            .get(key)
            .filter(|(_, expiry)| expiry.is_none_or(|expiry| expiry > Instant::now()))
            .map(|(value, _)| value.clone())
    }

    /// Seed an already-expired string entry (negative-cache expiry test).
    pub fn seed_expired_string(&self, key: &str, value: &str) {
        self.inner.lock().expect("fake kv poisoned").strings.insert(
            key.to_owned(),
            (
                value.to_owned(),
                Some(Instant::now() - Duration::from_secs(1)),
            ),
        );
    }

    /// Add a SET member.
    pub fn add_member(&self, set: &str, member: &str) {
        self.inner
            .lock()
            .expect("fake kv poisoned")
            .sets
            .entry(set.to_owned())
            .or_default()
            .insert(member.to_owned());
    }

    /// All members of a SET; empty when absent.
    pub fn members(&self, set: &str) -> Vec<String> {
        self.inner
            .lock()
            .expect("fake kv poisoned")
            .sets
            .get(set)
            .map(|members| members.iter().cloned().collect())
            .unwrap_or_default()
    }

    /// Successful compare-and-expire renewals so far.
    pub fn renew_count(&self) -> u64 {
        self.renews.load(Ordering::SeqCst)
    }

    /// The TTL passed to the last `track_pending` (reclaim-SET refresh).
    pub fn last_set_ttl_secs(&self) -> u64 {
        self.inner
            .lock()
            .expect("fake kv poisoned")
            .last_set_ttl_secs
    }
}

impl LockBackend for FakeKv {
    type Error = String;

    async fn try_acquire(&self, key: &str, token: &str, ttl_secs: u64) -> Result<bool, String> {
        let mut inner = self.inner.lock().expect("fake kv poisoned");
        if Self::live(&inner.strings, key) {
            return Ok(false);
        }
        inner.strings.insert(
            key.to_owned(),
            (
                token.to_owned(),
                Some(Instant::now() + Duration::from_secs(ttl_secs)),
            ),
        );
        Ok(true)
    }

    async fn renew(&self, key: &str, token: &str, ttl_secs: u64) -> Result<bool, String> {
        let mut inner = self.inner.lock().expect("fake kv poisoned");
        match inner.strings.get_mut(key) {
            Some((owner, expiry))
                if *owner == token && expiry.is_none_or(|expiry| expiry > Instant::now()) =>
            {
                *expiry = Some(Instant::now() + Duration::from_secs(ttl_secs));
                self.renews.fetch_add(1, Ordering::SeqCst);
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    async fn release(&self, key: &str, token: &str) -> Result<(), String> {
        let mut inner = self.inner.lock().expect("fake kv poisoned");
        if inner
            .strings
            .get(key)
            .is_some_and(|(owner, _)| *owner == token)
        {
            inner.strings.remove(key);
        }
        Ok(())
    }
}

impl LeaseBackend for FakeKv {
    async fn write_lease(&self, key: &str, token: &str, ttl_secs: u64) -> Result<(), String> {
        self.put_string(key, token, Some(ttl_secs));
        Ok(())
    }

    async fn lease_owner(&self, key: &str) -> Result<Option<String>, String> {
        Ok(self.get_string(key))
    }

    async fn renew_lease(&self, key: &str, token: &str, ttl_secs: u64) -> Result<bool, String> {
        LockBackend::renew(self, key, token, ttl_secs).await
    }

    async fn release_lease(&self, key: &str, token: &str) -> Result<(), String> {
        LockBackend::release(self, key, token).await
    }

    async fn track_pending(&self, member: &str, set_ttl_secs: u64) -> Result<(), String> {
        let mut inner = self.inner.lock().expect("fake kv poisoned");
        inner
            .sets
            .entry(keys::ytdlp_pending_resolves().to_owned())
            .or_default()
            .insert(member.to_owned());
        inner.last_set_ttl_secs = set_ttl_secs;
        Ok(())
    }

    async fn untrack_pending(&self, member: &str) -> Result<(), String> {
        if let Some(set) = self
            .inner
            .lock()
            .expect("fake kv poisoned")
            .sets
            .get_mut(keys::ytdlp_pending_resolves())
        {
            set.remove(member);
        }
        Ok(())
    }

    async fn pending_members(&self) -> Result<Vec<String>, String> {
        Ok(self.members(keys::ytdlp_pending_resolves()))
    }
}

impl NegCacheBackend for FakeKv {
    type Error = String;

    async fn read_failure(&self, hash: &str) -> Result<Option<String>, String> {
        Ok(self.get_string(&keys::ytdlp_neg(hash)))
    }

    async fn write_failure(&self, hash: &str, reason: &str) -> Result<(), String> {
        self.put_string(&keys::ytdlp_neg(hash), reason, Some(YTDLP_NEG_TTL_SECS));
        Ok(())
    }
}
