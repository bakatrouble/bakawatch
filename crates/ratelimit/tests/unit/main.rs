#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test code: a panic is the failure report"
)]

//! Unit tests: one module per src module, mirroring the src layout.

mod http;
mod keys;
mod metrics;
mod room;
