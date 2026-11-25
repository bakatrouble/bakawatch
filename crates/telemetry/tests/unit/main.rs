#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test code: a panic is the failure report"
)]

mod http_span;
mod init;
mod otlp_headers;
mod redact;
