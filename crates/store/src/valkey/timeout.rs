//! Per-operation Valkey bounds.
//!
//! A stalled Valkey must stall only the one call awaiting it, never every
//! handler. Every [`Store`](super::Store) command runs inside
//! [`with_timeout`]; a miss surfaces
//! [`Timeout`](super::StoreError::Timeout), which handlers already treat as
//! a store failure.
//!
//! Exceptions: the blocking SUBSCRIBE receive loop in `ws::room_cache` is
//! deliberately never timed out (a subscription is supposed to wait; the
//! cache resyncs on reconnect). Scripts share the same bound: a timed-out
//! script may have executed, so the write is unknown to the caller — log at
//! warn, never retry non-idempotent scripts here; the CAS retry path
//! resolves conflicts. Keys never log raw: they pass
//! [`bakawatch_telemetry::redact::redact`], one line per timeout.

use std::time::Duration;

use super::StoreError;
use bakawatch_telemetry::redact::redact;

/// Bound one Valkey round trip by `timeout`; see the module docs for the
/// policy (exceptions, scripts, logging). Generic over the/backend error so
/// tests can exercise the bound without naming client types.
#[allow(
    clippy::cast_possible_truncation,
    reason = "timeouts are seconds-scale; millis fit u64."
)]
pub async fn with_timeout<T, E>(
    op: &'static str,
    key: Option<&str>,
    timeout: Duration,
    fut: impl Future<Output = Result<T, E>>,
) -> Result<T, StoreError>
where
    StoreError: From<E>,
{
    if let Ok(outcome) = tokio::time::timeout(timeout, fut).await {
        Ok(outcome?)
    } else {
        let timeout_ms = timeout.as_millis() as u64;
        let key = key.map_or_default(|k| redact("key", k));
        tracing::warn!(op, key = %key, timeout_ms, "valkey operation timed out");
        Err(StoreError::Timeout { op, timeout_ms })
    }
}
