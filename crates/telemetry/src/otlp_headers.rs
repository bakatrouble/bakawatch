//! Auth headers for the same-origin OTLP browser proxy.
//!
//! The backend's own exporter (`opentelemetry-otlp`, see [`crate::init`])
//! reads `OTEL_EXPORTER_OTLP_HEADERS` from the process environment, and the
//! signal-specific `OTEL_EXPORTER_OTLP_TRACES_HEADERS` /
//! `OTEL_EXPORTER_OTLP_LOGS_HEADERS` take precedence when set. The browser
//! proxy forwards to the same collector, so it attaches the same headers.
//!
//! The library's parser is crate-private, so this module carries a minimal
//! copy of the spec format: comma-separated `key=value` pairs, split on the
//! first `=`, values percent-decoded. Malformed pairs are skipped.
//!
//! This module never mutates the environment. [`Signal::otlp_headers_with`] takes
//! the lookup as a closure so tests feed explicit pairs.

use axum::http::{HeaderMap, HeaderName, HeaderValue};

/// Generic OTLP header variable, used when the signal-specific one is unset.
pub const GENERIC_HEADERS_VAR: &str = "OTEL_EXPORTER_OTLP_HEADERS";

/// OTLP signal a browser proxy route forwards.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signal {
    /// `/v1/traces`.
    Traces,
    /// `/v1/logs`.
    Logs,
}

impl Signal {
    /// Signal-specific headers variable (takes precedence over the generic).
    const fn specific_var(self) -> &'static str {
        match self {
            Self::Traces => "OTEL_EXPORTER_OTLP_TRACES_HEADERS",
            Self::Logs => "OTEL_EXPORTER_OTLP_LOGS_HEADERS",
        }
    }
}

/// Parse `key=value,key=value` into a header map. Pairs with no `=`, an
/// empty or invalid header name, or a value that is not a valid header value
/// after percent-decoding are skipped. Never panics.
#[must_use]
pub fn parse_header_string(raw: &str) -> HeaderMap {
    let mut headers = HeaderMap::new();
    for pair in raw.split(',') {
        let Some((key, value)) = pair.split_once('=') else {
            continue;
        };
        let Ok(name) = HeaderName::from_bytes(key.trim().as_bytes()) else {
            continue;
        };
        let Ok(value) = HeaderValue::from_bytes(&percent_decode(value.trim())) else {
            continue;
        };
        headers.append(name, value);
    }
    headers
}

/// Decode `%XX` sequences. A `%` not followed by two hex digits is kept
/// literally, as the spec's lenient decoding does.
fn percent_decode(raw: &str) -> Vec<u8> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while let Some(&byte) = bytes.get(i) {
        if byte == b'%'
            && let Some(hi) = bytes.get(i + 1).and_then(|b| char::from(*b).to_digit(16))
            && let Some(lo) = bytes.get(i + 2).and_then(|b| char::from(*b).to_digit(16))
        {
            out.push(u8::try_from(hi * 16 + lo).unwrap_or(b'?'));
            i += 3;
        } else {
            out.push(byte);
            i += 1;
        }
    }
    out
}

impl Signal {
    /// Headers for `signal` resolved through `lookup` (a variable name to its
    /// value). The signal-specific variable wins; the generic one is the fallback.
    #[must_use]
    pub fn otlp_headers_with(self, lookup: impl Fn(&str) -> Option<String>) -> HeaderMap {
        lookup(self.specific_var())
            .or_else(|| lookup(GENERIC_HEADERS_VAR))
            .map_or_else(HeaderMap::new, |raw| parse_header_string(&raw))
    }
}

impl Signal {
    /// Headers the exporter would attach for this signal, read from the process
    /// environment. Empty when neither variable is set or nothing parses.
    #[must_use]
    pub fn otlp_headers(self) -> HeaderMap {
        self.otlp_headers_with(|name| std::env::var(name).ok())
    }
}
