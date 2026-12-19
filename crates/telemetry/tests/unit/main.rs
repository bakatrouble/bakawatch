#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test code: a panic is the failure report"
)]

mod http_span;
mod init;
mod redact;
mod scrub;
mod tunnel;
