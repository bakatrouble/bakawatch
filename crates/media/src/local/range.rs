//! `Range` parsing for the local-file range route (L01, PLAN §2.2).
//!
//! One single range only (PLAN §2.6: 256 KiB blocks are an internal cache
//! detail, not multi-range responses). Semantics follow RFC 9110 §14.2:
//! no header serves 200, a satisfiable byte range serves 206, an
//! out-of-range start serves 416. A malformed or multi-range header is
//! ignored and serves 200 — the RFC behavior for units the server does not
//! understand — so players recover instead of erroring.

/// `Cache-Control` max-age for range responses (PLAN §2.2: private, 15 s).
pub const MAX_AGE_SECS: u64 = 15;

/// One range read serves at most this many bytes (one 256 KiB cache block).
/// The range route clamps a larger client `Range` to `start..start + MAX`
/// and answers 206 with the capped `Content-Range`, so a single read never
/// allocates more than this no matter how much the client asks for.
pub const MAX_SINGLE_READ_BYTES: u64 = 256 * 1024;

/// Parsed outcome of one `Range` header against a known total size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParsedRange {
    /// No (usable) range: serve the whole object with 200.
    Full,
    /// Inclusive byte range `[start, end]` (already clamped to the size).
    Ranged {
        /// First byte to serve.
        start: u64,
        /// Last byte to serve, inclusive.
        end: u64,
    },
}

/// Why a range cannot be satisfied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RangeError {
    /// Start is past the end of the object (or the object is empty).
    Unsatisfiable,
}

fn parse_u64(text: &str) -> Option<u64> {
    let text = text.trim();
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// Parse `header` (the raw `Range` value, if any) against `size`.
///
/// `size == 0`: `None` parses to [`ParsedRange::Full`]; any range is
/// [`RangeError::Unsatisfiable`].
pub fn parse_range_header(header: Option<&str>, size: u64) -> Result<ParsedRange, RangeError> {
    let Some(header) = header else {
        return Ok(ParsedRange::Full);
    };
    if size == 0 {
        return Err(RangeError::Unsatisfiable);
    }
    let Some(spec) = header.trim().strip_prefix("bytes=") else {
        // Unknown unit: ignore the header (RFC 9110 §14.2).
        return Ok(ParsedRange::Full);
    };
    if spec.contains(',') {
        // Multi-range is not served: ignore the header.
        return Ok(ParsedRange::Full);
    }
    let (start_text, end_text) = spec.split_once('-').unwrap_or((spec, ""));
    if start_text.trim().is_empty() {
        // Suffix range `bytes=-N`: the last N bytes.
        let Some(suffix) = parse_u64(end_text) else {
            return Ok(ParsedRange::Full);
        };
        if suffix == 0 {
            return Ok(ParsedRange::Full);
        }
        let start = size.saturating_sub(suffix);
        return Ok(ParsedRange::Ranged {
            start,
            end: size - 1,
        });
    }
    let Some(start) = parse_u64(start_text) else {
        return Ok(ParsedRange::Full);
    };
    if start >= size {
        return Err(RangeError::Unsatisfiable);
    }
    if end_text.trim().is_empty() {
        return Ok(ParsedRange::Ranged {
            start,
            end: size - 1,
        });
    }
    let Some(end) = parse_u64(end_text) else {
        return Ok(ParsedRange::Full);
    };
    if end < start {
        return Err(RangeError::Unsatisfiable);
    }
    Ok(ParsedRange::Ranged {
        start,
        end: end.min(size - 1),
    })
}

/// `Content-Range` value for a 206 response, or for the 416 `*/size` form.
#[must_use]
pub fn content_range_value(start: u64, end: u64, size: u64) -> String {
    format!("bytes {start}-{end}/{size}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_range_serves_full() {
        assert_eq!(parse_range_header(None, 1000), Ok(ParsedRange::Full));
    }

    #[test]
    fn valid_ranges_clamp_and_slice() {
        assert_eq!(
            parse_range_header(Some("bytes=0-99"), 1000),
            Ok(ParsedRange::Ranged { start: 0, end: 99 })
        );
        assert_eq!(
            parse_range_header(Some("bytes=500-"), 1000),
            Ok(ParsedRange::Ranged {
                start: 500,
                end: 999
            })
        );
        // End past the size clamps.
        assert_eq!(
            parse_range_header(Some("bytes=900-5000"), 1000),
            Ok(ParsedRange::Ranged {
                start: 900,
                end: 999
            })
        );
        // Suffix range takes the tail; an oversized suffix takes all.
        assert_eq!(
            parse_range_header(Some("bytes=-100"), 1000),
            Ok(ParsedRange::Ranged {
                start: 900,
                end: 999
            })
        );
        assert_eq!(
            parse_range_header(Some("bytes=-5000"), 1000),
            Ok(ParsedRange::Ranged { start: 0, end: 999 })
        );
    }

    #[test]
    fn out_of_range_is_unsatisfiable() {
        assert_eq!(
            parse_range_header(Some("bytes=1000-"), 1000),
            Err(RangeError::Unsatisfiable)
        );
        assert_eq!(
            parse_range_header(Some("bytes=5000-6000"), 1000),
            Err(RangeError::Unsatisfiable)
        );
        assert_eq!(
            parse_range_header(Some("bytes=200-100"), 1000),
            Err(RangeError::Unsatisfiable)
        );
        assert_eq!(
            parse_range_header(Some("bytes=0-0"), 0),
            Err(RangeError::Unsatisfiable)
        );
    }

    #[test]
    fn invalid_headers_are_ignored_to_full() {
        for header in [
            "bytes=abc",
            "bytes=1-2-3",
            "bytes=-",
            "bytes=-0",
            "bytes=5-x",
            "items=0-99",
            "bytes=0-99,200-299",
            "bytes=",
        ] {
            assert_eq!(
                parse_range_header(Some(header), 1000),
                Ok(ParsedRange::Full),
                "{header}"
            );
        }
    }

    #[test]
    fn content_range_formats() {
        assert_eq!(content_range_value(0, 99, 1000), "bytes 0-99/1000");
        assert_eq!(content_range_value(0, 999, 1000), "bytes 0-999/1000");
    }
}
