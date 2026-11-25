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
//! This module never mutates the environment. [`otlp_headers_with`] takes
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

/// Headers the exporter would attach for `signal`, read from the process
/// environment. Empty when neither variable is set or nothing parses.
#[must_use]
pub fn otlp_headers(signal: Signal) -> HeaderMap {
    otlp_headers_with(signal, |name| std::env::var(name).ok())
}

/// Headers for `signal` resolved through `lookup` (a variable name to its
/// value). The signal-specific variable wins; the generic one is the fallback.
#[must_use]
pub fn otlp_headers_with(signal: Signal, lookup: impl Fn(&str) -> Option<String>) -> HeaderMap {
    lookup(signal.specific_var())
        .or_else(|| lookup(GENERIC_HEADERS_VAR))
        .map_or_else(HeaderMap::new, |raw| parse_header_string(&raw))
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

#[cfg(test)]
mod tests {
    use super::*;

    fn lookup_from(
        pairs: &'static [(&'static str, &'static str)],
    ) -> impl Fn(&str) -> Option<String> {
        move |name| {
            pairs
                .iter()
                .find(|(k, _)| *k == name)
                .map(|(_, v)| (*v).to_owned())
        }
    }

    #[test]
    fn comma_separated_pairs_parse() {
        let headers = parse_header_string("x-one=1, x-two = 2 ,x-three=three=with-equals");
        assert_eq!(headers.get("x-one").unwrap(), "1");
        assert_eq!(headers.get("x-two").unwrap(), "2");
        assert_eq!(headers.get("x-three").unwrap(), "three=with-equals");
    }

    #[test]
    fn percent_decoding_applies_to_values() {
        let headers = parse_header_string("Authorization=Basic%20dXNlcjpwYXNz");
        assert_eq!(headers.get("authorization").unwrap(), "Basic dXNlcjpwYXNz");
        // Lenient: a stray `%` stays literal, bad hex is not decoded.
        let headers = parse_header_string("x-a=100%,x-b=%zz,x-c=%41%42");
        assert_eq!(headers.get("x-a").unwrap(), "100%");
        assert_eq!(headers.get("x-b").unwrap(), "%zz");
        assert_eq!(headers.get("x-c").unwrap(), "AB");
    }

    #[test]
    fn malformed_pairs_are_skipped() {
        let headers = parse_header_string(
            "novalue,,=empty-name,Bad Name=x,h\u{e9}ader=x,x-nl=%0A,x-ok=kept,",
        );
        assert_eq!(headers.len(), 1);
        assert_eq!(headers.get("x-ok").unwrap(), "kept");
        assert!(parse_header_string("").is_empty());
        assert!(parse_header_string(",,,").is_empty());
    }

    #[test]
    fn signal_specific_var_overrides_generic() {
        let both = lookup_from(&[
            (
                "OTEL_EXPORTER_OTLP_TRACES_HEADERS",
                "Authorization=traces-token",
            ),
            ("OTEL_EXPORTER_OTLP_HEADERS", "Authorization=generic-token"),
        ]);
        let traces = otlp_headers_with(Signal::Traces, &both);
        assert_eq!(traces.get("authorization").unwrap(), "traces-token");
        // Logs has no specific var set, so it falls back to the generic one.
        let logs = otlp_headers_with(Signal::Logs, &both);
        assert_eq!(logs.get("authorization").unwrap(), "generic-token");
    }

    #[test]
    fn generic_var_used_when_specific_unset() {
        let generic = lookup_from(&[("OTEL_EXPORTER_OTLP_HEADERS", "x-a=1")]);
        assert_eq!(
            otlp_headers_with(Signal::Traces, &generic)
                .get("x-a")
                .unwrap(),
            "1"
        );
        assert_eq!(
            otlp_headers_with(Signal::Logs, &generic)
                .get("x-a")
                .unwrap(),
            "1"
        );
    }

    #[test]
    fn nothing_set_yields_empty_map() {
        let none = lookup_from(&[]);
        assert!(otlp_headers_with(Signal::Traces, &none).is_empty());
        assert!(otlp_headers_with(Signal::Logs, &none).is_empty());
    }
}
