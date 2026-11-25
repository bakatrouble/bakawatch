//! Server-side duration policy for items with no known length.
//!
//! Direct-file playlist items resolved without metadata (the native fast path
//! in [`crate::resolve`] sets `duration_secs: None`) leave the queue's `ended`
//! check and the thumbnail frame offset
//! ([`crate::thumbnail::keys::offset_secs`]) without a duration. This module
//! owns what may be probed and which lengths are acceptable; the ffprobe read
//! itself lives in [`crate::ffprobe`] (ffprobe seeks over HTTP, so it reads
//! the moov box wherever it sits — measured ~0.44 s on the BBB test URL,
//! reading only part of the file).
//!
//! Security: the fetch URL passes the same SSRF gate as the thumbnail path
//! ([`assert_public_http_url_resolved_with_allowlist`]) **before** anything
//! spawns, and ffprobe then reads the checked URL directly. Note the same
//! DNS-rebind window as the thumbnail path: the hostname is resolved for the
//! gate, then resolved again by ffprobe's own HTTP client, so a hostile DNS
//! could answer differently between the two lookups. The thumbnail path has
//! the identical gap; no new mechanism is introduced here.
//!
//! Policy: the length must be finite, positive, and at most
//! [`MAX_DURATION_SECS`] (24 h, like the local-add bound). The process budget
//! is [`crate::ffprobe::PROBE_TIMEOUT`]; easy-ffprobe cannot pass `-timeout`,
//! `-probesize`, `-analyzeduration`, or `-protocol_whitelist` (see the
//! [`crate::ffprobe`] module docs). Any failure (timeout, unparsable output,
//! out-of-range length) is `Err` — the caller leaves the item unchanged.

use bakawatch_egress::guard::AllowList;
use bakawatch_egress::guard::DnsLookup;
use bakawatch_egress::guard::assert_public_http_url_resolved_with_allowlist;

use crate::ffprobe::DurationError;

/// Largest duration accepted as sane: 24 h, like the local-add bound.
pub const MAX_DURATION_SECS: f64 = 86_400.0;

/// Container duration in seconds for the file at `fetch_url`, or why the
/// probe failed. `fetch_url` is SSRF-checked first; ffprobe then reads the
/// checked URL directly, and the reported length is range-checked. Any
/// failure is a plain error for the caller to swallow: a failed probe is a
/// no-op on the item.
pub async fn probe_duration(
    fetch_url: &str,
    allow: &AllowList,
    dns: &(dyn DnsLookup + Send + Sync),
) -> Result<f64, DurationError> {
    let checked = assert_public_http_url_resolved_with_allowlist(fetch_url, dns, allow)
        .map_err(|e| DurationError::Blocked(e.to_string()))?;
    checked_duration(crate::ffprobe::probe_duration(checked.as_str()).await?)
}

/// The sane-range policy: finite, positive, at most [`MAX_DURATION_SECS`].
/// A parsed length outside the range is a probe failure, not a duration.
pub fn checked_duration(secs: f64) -> Result<f64, DurationError> {
    if secs.is_finite() && secs > 0.0 && secs <= MAX_DURATION_SECS {
        Ok(secs)
    } else {
        Err(DurationError::Probe(format!(
            "duration out of range: {secs}"
        )))
    }
}
