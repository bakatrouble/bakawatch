//! Per-operation Valkey bounds (SYNC-114).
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
//! [`redact_key`], one line per timeout.

use std::time::Duration;

use super::StoreError;

/// Bound one Valkey round trip by `timeout`; see the module docs for the
/// policy (exceptions, scripts, logging). Generic over the/backend error so
/// tests can exercise the bound without naming client types.
#[allow(clippy::cast_possible_truncation)] // timeouts are seconds-scale; millis fit u64.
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

/// Redact one value for a timeout log line, shared by the Valkey command
/// wrapper and the room-state publisher.
///
/// Same mapping as the telemetry `redact` helper in the monolith (which the
/// store crate cannot depend on): secret-bearing keys become `[REDACTED]`,
/// user keys hash to a stable `user:<sha256-8>` pseudonym, emails collapse,
/// URLs collapse to scheme://host, and everything else passes through. Keys
/// here are always logged under the literal field name `"key"`, so the
/// key-shape branches never fire — only the value-shape ones (email, URL)
/// can — but the full mapping is kept so the log line matches the monolith.
pub(crate) fn redact(key: &str, value: &str) -> String {
    let k = key.to_lowercase();
    if [
        "usersecret",
        "joinpassword",
        "password",
        "passwd",
        "token",
        "secret",
    ]
    .iter()
    .chain(["session", "cookie", "authorization", "capabilit"].iter())
    .any(|s| k.contains(s))
    {
        return "[REDACTED]".to_owned();
    }
    if value.contains("/api/media/proxy/") {
        return redact_proxy_path(value);
    }
    let flat: String = k.chars().filter(|c| *c != '_' && *c != '-').collect();
    if k.contains("user") || k.contains("username") || flat.contains("displayname") {
        return pseudonym("user", value);
    }
    if k.contains("email") || contains_email(value) {
        return "[REDACTED_EMAIL]".to_owned();
    }
    if let Some(host) = host_of_url(value) {
        return host;
    }
    value.to_owned()
}

fn pseudonym(kind: &str, value: &str) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(value.as_bytes());
    let hex = digest[..4]
        .iter()
        .fold(String::with_capacity(8), |mut hex, b| {
            let _ = std::fmt::Write::write_fmt(&mut hex, format_args!("{b:02x}"));
            hex
        });
    format!("{kind}:{hex}")
}

fn redact_proxy_path(value: &str) -> String {
    let marker = "/api/media/proxy/";
    let Some(start) = value.find(marker) else {
        return value.to_owned();
    };
    let after = &value[start + marker.len()..];
    let end = after.find('/').unwrap_or(after.len());
    format!("{}{marker}[REDACTED]{}", &value[..start], &after[end..])
}

fn contains_email(value: &str) -> bool {
    value.split_whitespace().any(|token| {
        let token = token.trim_matches(|c: char| c.is_ascii_punctuation() && c != '@');
        match token.split_once('@') {
            Some((local, domain)) => {
                !local.is_empty() && domain.contains('.') && !domain.starts_with('.')
            }
            None => false,
        }
    })
}

fn host_of_url(value: &str) -> Option<String> {
    let url = url::Url::parse(value.trim()).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let host = url.host_str()?;
    Some(match url.port() {
        Some(port) => format!("{}://{host}:{port}", url.scheme()),
        None => format!("{}://{host}", url.scheme()),
    })
}
