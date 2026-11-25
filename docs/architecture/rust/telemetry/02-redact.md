# Redaction and OTLP collector headers

Modules: `crates/telemetry/src/redact.rs`, `otlp_headers.rs`.

| Module | Dependencies |
| --- | --- |
| `redact.rs` | `sha2::{Digest, Sha256}`, `url::Url` |
| `otlp_headers.rs` | `axum::http::{HeaderMap, HeaderName, HeaderValue}`, `std::env` |

## `redact.rs` — one redaction helper

Rule order in `redact` (first match wins):

1. Secret-bearing key (`usersecret`, `joinpassword`, `password`, `passwd`,
   `token`, `secret`, `session`, `cookie`, `authorization`, `capabilit` as a
   substring, case-insensitive) → `[REDACTED]`.
2. Value contains `/api/media/proxy/` → keep the path shape, replace the token
   segment with `[REDACTED]`.
3. Key contains `user`/`username`, or the key with `_`/`-` stripped contains
   `displayname` → `user:<sha256-8>` pseudonym.
4. Key contains `email` or the value looks like an email → `[REDACTED_EMAIL]`.
5. Value parses as an `http`/`https` URL → `scheme://host[:port]`.
6. Otherwise the value unchanged.

Room slugs pass through raw: the slug is the room's join link, so hashing it
adds no privacy.

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `redact` | `pub fn redact(key: &str, value: &str) -> String` | Applies the rules above. | Allocates; no I/O. |
| `pseudonym` | `fn pseudonym(kind: &str, value: &str) -> String` (private) | SHA-256 of the value, first 4 bytes hex → `{kind}:{8 hex}`. | None. |
| `redact_proxy_path` | `fn redact_proxy_path(value: &str) -> String` (private) | Replaces the segment after `/api/media/proxy/` with `[REDACTED]`, keeps the rest. | None. |
| `contains_email` | `fn contains_email(value: &str) -> bool` (private) | Whitespace-split tokens with a local part and a dotted domain, punctuation trimmed (`@` kept). | None. |
| `host_of_url` | `fn host_of_url(value: &str) -> Option<String>` (private) | Parses an `http`/`https` URL and returns `scheme://host[:port]`. | None. |

## `otlp_headers.rs` — collector auth headers for the browser proxy

The backend exporter reads `OTEL_EXPORTER_OTLP_HEADERS` (and the
signal-specific `..._TRACES_HEADERS` / `..._LOGS_HEADERS`) itself; the browser
proxy forwards to the same collector and must attach the same headers. The
library parser is crate-private, so this module carries a minimal copy: pairs
`key=value` split on the first `=`, values percent-decoded, malformed pairs
skipped. It never mutates the environment.

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `GENERIC_HEADERS_VAR` | `pub const &str = "OTEL_EXPORTER_OTLP_HEADERS"` | Fallback variable. | — |
| `Signal` | `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum` | `Traces`, `Logs`. | — |
| `Signal::specific_var` | `const fn specific_var(self) -> &'static str` (private) | `OTEL_EXPORTER_OTLP_TRACES_HEADERS` / `OTEL_EXPORTER_OTLP_LOGS_HEADERS`. | None. |
| `otlp_headers` | `pub fn otlp_headers(signal: Signal) -> HeaderMap` | Resolves through `std::env::var`; empty map when neither variable is set. | Reads the process environment. |
| `otlp_headers_with` | `pub fn otlp_headers_with(signal: Signal, lookup: impl Fn(&str) -> Option<String>) -> HeaderMap` | Same through an injected lookup (tests). Signal-specific wins; generic is the fallback. | None. |
| `parse_header_string` | `pub fn parse_header_string(raw: &str) -> HeaderMap` | Parses `key=value,key=value`; skips pairs without `=`, invalid header names and invalid values. Never panics. | None. |
| `percent_decode` | `fn percent_decode(raw: &str) -> Vec<u8>` (private) | Decodes `%XX`; a `%` not followed by two hex digits is kept literally (lenient, per the spec). | Allocates. |
