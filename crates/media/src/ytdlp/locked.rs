//! Live extractor wrapper: yt-dlp extracts under the cluster-wide
//! single-flight lock.
//!
//! [`LockedExtractor`] wraps the real [`Extractor`] with [`with_extract_lock`]
//! keyed by `sha256(shaped URL)`. The lock holder extracts; waiters poll the
//! lock and then run the same wrapped extract, which the crate's own Redis
//! cache turns into a cache hit once the holder has stored it. The lock keeps
//! two rooms or items asking for one URL from running yt-dlp at the same time.

use bakawatch_store::Store;
use bakawatch_store::repos::tokens::url_sha256_hex;
use bakawatch_store::valkey::StoreError;

use super::lock::with_extract_lock;
use super::runner::VideoInfo;
use crate::resolve::{ExtractFailure, Extractor};
use bakawatch_store::repos::leases::LockError;

/// The live [`Extractor`]: every extract runs under the URL's single-flight
/// lock.
pub struct LockedExtractor<'a, E> {
    inner: &'a E,
    store: &'a Store,
    timeout_ms: u64,
}

impl<'a, E> LockedExtractor<'a, E> {
    /// Wrap `inner` with the lock.
    #[must_use]
    pub fn new(inner: &'a E, store: &'a Store, timeout_ms: u64) -> Self {
        Self {
            inner,
            store,
            timeout_ms,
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
        match with_extract_lock(
            self.store,
            &hash,
            self.timeout_ms,
            || async { Ok::<_, StoreError>(None) },
            || self.inner.extract(url, format_args),
        )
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
