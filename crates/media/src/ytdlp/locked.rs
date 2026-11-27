//! Live extractor wrapper: yt-dlp extracts under the cluster-wide
//! single-flight lock.
//!
//! [`LockedExtractor`] wraps the real [`Extractor`] with [`with_extract_lock`]
//! keyed by `sha256(shaped URL)`. The lock holder extracts; waiters poll the
//! crate's shared Redis video cache ([`VideoCacheReader`]) and return that
//! metadata once the holder has stored it, so two rooms or items asking for
//! the same URL do not run yt-dlp twice.
//!
//! The cache read is optional: the uncached stale-refresh resolver has no
//! crate cache to consult, so it waits for the lock and then extracts itself.

use bakawatch_store::Store;
use bakawatch_store::tokens::url_sha256_hex;
use bakawatch_store::valkey::StoreError;
use yt_dlp::cache::backend::VideoBackend;
use yt_dlp::cache::backend::redis::RedisVideoCache;

use super::lock::{LockError, with_extract_lock};
use super::runner::VideoInfo;
use crate::resolve::{ExtractFailure, Extractor};

/// Reader over the crate's Redis video cache (`yt-dlp:video:{hash}`).
///
/// The crate writes this cache from `fetch_video_infos`, so a waiter behind
/// the extract lock can pick up the holder's metadata without another
/// extract. `None` (`connect` returned no reader) means waiters poll the
/// lock only.
pub struct VideoCacheReader {
    cache: RedisVideoCache,
}

impl VideoCacheReader {
    /// Open the cache reader against `VALKEY_URL`. `None` when the client
    /// cannot be built or reached; the lock then works without cache hits.
    pub async fn connect(valkey_url: &str) -> Option<Self> {
        match RedisVideoCache::new(valkey_url.to_owned(), None).await {
            Ok(cache) => Some(Self { cache }),
            Err(err) => {
                tracing::debug!(err = %err, "yt-dlp cache reader unavailable");
                None
            }
        }
    }

    /// Cached metadata for `url`, if the crate has stored it.
    async fn read(&self, url: &str) -> Option<VideoInfo> {
        match self.cache.get(url).await {
            Ok(Some(video)) => Some(VideoInfo::from(video)),
            Ok(None) => None,
            Err(err) => {
                tracing::debug!(err = %err, "yt-dlp cache read failed");
                None
            }
        }
    }
}

/// The live [`Extractor`]: every extract runs under the URL's single-flight
/// lock.
pub struct LockedExtractor<'a, E> {
    inner: &'a E,
    store: &'a Store,
    timeout_ms: u64,
    cache: Option<&'a VideoCacheReader>,
}

impl<'a, E> LockedExtractor<'a, E> {
    /// Wrap `inner` with the lock; `cache` enables waiter cache hits.
    #[must_use]
    pub fn new(
        inner: &'a E,
        store: &'a Store,
        timeout_ms: u64,
        cache: Option<&'a VideoCacheReader>,
    ) -> Self {
        Self {
            inner,
            store,
            timeout_ms,
            cache,
        }
    }
}

impl<E: Extractor + Sync> Extractor for LockedExtractor<'_, E> {
    async fn extract(
        &self,
        url: &str,
        format_args: &[String],
    ) -> Result<VideoInfo, ExtractFailure> {
        let hash = url_sha256_hex(url);
        let cache = self.cache;
        let read_ready = || async move {
            match cache {
                Some(reader) => Ok::<_, StoreError>(reader.read(url).await),
                None => Ok(None),
            }
        };
        match with_extract_lock(self.store, &hash, self.timeout_ms, read_ready, || {
            self.inner.extract(url, format_args)
        })
        .await
        {
            Ok(info) => Ok(info),
            Err(LockError::Work(err)) => Err(err),
            Err(LockError::Backend(err)) => {
                Err(ExtractFailure(format!("extract lock unavailable: {err}")))
            }
            Err(LockError::Timeout) => Err(ExtractFailure(
                "timed out waiting for another extract of this URL".to_owned(),
            )),
        }
    }
}
