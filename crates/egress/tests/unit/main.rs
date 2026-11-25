#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test code: a panic is the failure report"
)]

mod config;
mod endpoint;
mod proxy;
mod target;
mod tests;
