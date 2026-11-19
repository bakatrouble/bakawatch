//! 60 s negative failure cache for yt-dlp extracts (N02, PLAN §4).
//!
//! After a failed extract for a URL hash, the failure reason is stored at
//! `media:ytdlp:neg:{hash}` with a 60 s TTL. A fetch with a live negative
//! entry returns the cached failure without calling yt-dlp. Successful
//! results are never stored here — the crate's `cache-redis` backend owns
//! those keys (PLAN §9).

#[cfg(test)]
#[allow(dead_code)]
#[allow(clippy::duplicate_mod)]
#[path = "../../../tests/support/kevy_store.rs"]
mod kevy_store;
use std::fmt::{Debug, Display};
use std::future::Future;

use crate::storage::valkey::{Store, YTDLP_NEG_TTL_SECS, keys};

/// Failures from [`fetch_with_neg_cache`].
#[derive(Debug)]
pub enum GuardedExtractError<BE, EE> {
    /// A live negative entry: the cached failure, no extract ran.
    CachedFailure(String),
    /// A fresh extract failure (also stored for 60 s, best-effort).
    Extract(EE),
    /// A negative-cache backend command failed.
    Backend(BE),
}

impl<BE: Display, EE: Display> Display for GuardedExtractError<BE, EE> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::CachedFailure(reason) => write!(f, "yt-dlp cached failure: {reason}"),
            Self::Extract(err) => write!(f, "yt-dlp extract failed: {err}"),
            Self::Backend(err) => write!(f, "yt-dlp negative cache failed: {err}"),
        }
    }
}

/// Storage seam for the negative cache. Implemented for [`Store`];
/// tests use the in-process test backend.
pub trait NegCacheBackend: Sync {
    /// Backend error; any error fails the caller (never silent).
    type Error: Debug + Send;
    /// The cached failure reason, or `None` when absent or expired.
    fn read_failure(
        &self,
        hash: &str,
    ) -> impl Future<Output = Result<Option<String>, Self::Error>> + Send;
    /// Store `reason` for [`YTDLP_NEG_TTL_SECS`].
    fn write_failure(
        &self,
        hash: &str,
        reason: &str,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
}

impl NegCacheBackend for Store {
    type Error = crate::storage::valkey::StoreError;

    async fn read_failure(&self, hash: &str) -> Result<Option<String>, Self::Error> {
        self.get(&keys::ytdlp_neg(hash)).await
    }

    async fn write_failure(&self, hash: &str, reason: &str) -> Result<(), Self::Error> {
        self.set_with_ttl(&keys::ytdlp_neg(hash), reason, YTDLP_NEG_TTL_SECS)
            .await
    }
}

/// Fetch through the negative cache: a live `media:ytdlp:neg:{hash}` entry
/// short-circuits to [`GuardedExtractError::CachedFailure`] without running
/// `extract`. A fresh failure is cached for 60 s (best-effort: a cache write
/// failure never masks the extract error). Successes are not stored.
pub async fn fetch_with_neg_cache<B, F, Fut, T, E>(
    backend: &B,
    url_hash: &str,
    extract: F,
) -> Result<T, GuardedExtractError<B::Error, E>>
where
    B: NegCacheBackend,
    F: FnOnce() -> Fut,
    Fut: Future<Output = Result<T, E>> + Send,
    E: Debug + Send,
{
    if let Some(reason) = backend
        .read_failure(url_hash)
        .await
        .map_err(GuardedExtractError::Backend)?
    {
        return Err(GuardedExtractError::CachedFailure(reason));
    }
    match extract().await {
        Ok(value) => Ok(value),
        Err(err) => {
            let _ = backend.write_failure(url_hash, &format!("{err:?}")).await;
            Err(GuardedExtractError::Extract(err))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn live_reason(backend: &KevyStore, hash: &str) -> Option<String> {
        backend.get(&keys::ytdlp_neg(hash))
    }

    use super::kevy_store::KevyStore;
    #[test]
    fn negative_ttl_is_sixty_seconds() {
        assert_eq!(YTDLP_NEG_TTL_SECS, 60);
        assert_eq!(keys::ytdlp_neg("h1"), "media:ytdlp:neg:h1");
    }

    #[tokio::test]
    async fn hit_avoids_the_extract() {
        let backend = KevyStore::default();
        backend
            .write_failure("abc", "network down")
            .await
            .expect("seed");
        let calls = Arc::new(AtomicU64::new(0));
        let err = fetch_with_neg_cache(&backend, "abc", || {
            calls.fetch_add(1, Ordering::SeqCst);
            async { Ok::<_, String>("unreachable".to_owned()) }
        })
        .await
        .expect_err("cached failure");
        assert!(
            matches!(err, GuardedExtractError::CachedFailure(reason) if reason == "network down")
        );
        assert_eq!(calls.load(Ordering::SeqCst), 0, "extract must not run");
    }

    #[tokio::test]
    async fn miss_runs_extract_and_caches_failure() {
        let backend = KevyStore::default();
        let calls = Arc::new(AtomicU64::new(0));
        let err = fetch_with_neg_cache(&backend, "abc", || {
            calls.fetch_add(1, Ordering::SeqCst);
            async { Err::<String, String>("boom".to_owned()) }
        })
        .await
        .expect_err("fresh failure");
        assert!(matches!(err, GuardedExtractError::Extract(e) if e == "boom"));
        assert_eq!(live_reason(&backend, "abc").as_deref(), Some("\"boom\""));
        // Second call hits the negative entry without running the extract.
        let err = fetch_with_neg_cache(&backend, "abc", || async {
            calls.fetch_add(1, Ordering::SeqCst);
            Ok::<_, String>(String::new())
        })
        .await
        .expect_err("cached failure");
        assert!(matches!(err, GuardedExtractError::CachedFailure(_)));
        assert_eq!(calls.load(Ordering::SeqCst), 1, "extract ran once");
    }

    #[tokio::test]
    async fn success_is_never_cached() {
        let backend = KevyStore::default();
        let got = fetch_with_neg_cache(&backend, "abc", || async {
            Ok::<_, String>("video".to_owned())
        })
        .await
        .expect("success passes through");
        assert_eq!(got, "video");
        assert_eq!(live_reason(&backend, "abc"), None);
    }

    #[tokio::test]
    async fn expired_entry_runs_the_extract() {
        let backend = KevyStore::default();
        backend.set(&keys::ytdlp_neg("abc"), "stale");
        backend.del(&keys::ytdlp_neg("abc"));
        let got = fetch_with_neg_cache(&backend, "abc", || async {
            Ok::<_, String>("fresh".to_owned())
        })
        .await
        .expect("expired entry is ignored");
        assert_eq!(got, "fresh");
    }
}
