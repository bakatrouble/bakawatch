# Redaction and Sentry scrubbing

Modules: `crates/telemetry/src/redact.rs`, `scrub.rs`.

| Module | Dependencies |
| --- | --- |
| `redact.rs` | `sha2::{Digest, Sha256}`, `url::Url` |
| `scrub.rs` | `sentry::protocol::{Event, Log, Value}`, `crate::redact` |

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
| `redact` | `pub fn redact(key: &str, value: &str) -> String` | Applies the rules above. Call sites in `store`, `media`, `ws` and `auth` use it for span fields and log attributes. | Allocates; no I/O. |
| `pseudonym` | `fn pseudonym(kind: &str, value: &str) -> String` (private) | SHA-256 of the value, first 4 bytes hex → `{kind}:{8 hex}`. | None. |
| `redact_proxy_path` | `fn redact_proxy_path(value: &str) -> String` (private) | Replaces the segment after `/api/media/proxy/` with `[REDACTED]`, keeps the rest. | None. |
| `contains_email` | `fn contains_email(value: &str) -> bool` (private) | Whitespace-split tokens with a local part and a dotted domain, punctuation trimmed (`@` kept). | None. |
| `host_of_url` | `fn host_of_url(value: &str) -> Option<String>` (private) | Parses an `http`/`https` URL and returns `scheme://host[:port]`. | None. |

Benchmark: `crates/telemetry/benches/redact.rs`.

## `scrub.rs` — Sentry `before_send` hooks

The SDK passes every error event to `scrub_event` and every structured log to
`scrub_log` before it leaves the process (`init.rs` `ClientOptions`). Both
return `Some(..)`: nothing is dropped, only text is rewritten. The SDK has no
hook for transactions, so span fields are redacted where each span is created
(see [03-spans-logs.md](03-spans-logs.md)).

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `scrub_value` | `fn scrub_value(key: &str, value: &mut Value)` (private) | Redacts every string under `key`, recursing into objects and arrays; an object member is redacted under its own key. | None. |
| `scrub_log` | `pub fn scrub_log(log: Log) -> Option<Log>` | Body through `redact("message", ..)`; every attribute through `scrub_value` under its own key. | None. |
| `scrub_event` | `pub fn scrub_event(event: Event<'static>) -> Option<Event<'static>>` | `message`, `logentry` text and params, every exception value (as `message`), `extra` values under their keys, and `tags` under their keys. | None. |
