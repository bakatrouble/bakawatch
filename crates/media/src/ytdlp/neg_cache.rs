//! 60 s negative failure cache for yt-dlp extracts.
//!
//! After a failed extract for a URL hash, the failure reason is stored at
//! `media:ytdlp:neg:{hash}` with a 60 s TTL. A fetch with a live negative
//! entry returns the cached failure without calling yt-dlp. Successful
//! results are never stored here — the crate's `cache-redis` backend owns
//! those keys.
use std::fmt::{Debug, Display};
use std::future::Future;

use bakawatch_store::Store;
use bakawatch_store::valkey::StoreError;

/// Failures from [`fetch_with_neg_cache`].
#[derive(Debug)]
pub enum GuardedExtractError<EE> {
    /// A live negative entry: the cached failure, no extract ran.
    CachedFailure(String),
    /// A fresh extract failure (also stored for 60 s, best-effort).
    Extract(EE),
    /// A negative-cache backend command failed.
    Backend(StoreError),
}

impl<EE: Display> Display for GuardedExtractError<EE> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::CachedFailure(reason) => write!(f, "yt-dlp cached failure: {reason}"),
            Self::Extract(err) => write!(f, "yt-dlp extract failed: {err}"),
            Self::Backend(err) => write!(f, "yt-dlp negative cache failed: {err}"),
        }
    }
}

/// Fetch through the negative cache: a live `media:ytdlp:neg:{hash}` entry
/// short-circuits to [`GuardedExtractError::CachedFailure`] without running
/// `extract`. A fresh failure is cached for 60 s (best-effort: a cache write
/// failure never masks the extract error). Successes are not stored.
pub async fn fetch_with_neg_cache<F, Fut, T, E>(
    store: &Store,
    url_hash: &str,
    extract: F,
) -> Result<T, GuardedExtractError<E>>
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = Result<T, E>> + Send,
    E: Debug + Send,
{
    if let Some(reason) = store
        .media
        .read_failure(url_hash)
        .await
        .map_err(GuardedExtractError::Backend)?
    {
        return Err(GuardedExtractError::CachedFailure(reason));
    }
    match extract().await {
        Ok(value) => Ok(value),
        Err(err) => {
            let _ = store
                .media
                .write_failure(url_hash, &format!("{err:?}"))
                .await;
            Err(GuardedExtractError::Extract(err))
        }
    }
}

#[cfg(test)]
mod tests {
    use bakawatch_store::valkey::{YTDLP_NEG_TTL_SECS, keys};

    #[test]
    fn negative_ttl_is_sixty_seconds() {
        assert_eq!(YTDLP_NEG_TTL_SECS, 60);
        assert_eq!(keys::ytdlp_neg("h1"), "media:ytdlp:neg:h1");
    }
}
