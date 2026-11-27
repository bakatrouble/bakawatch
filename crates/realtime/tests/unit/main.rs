#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test code: a panic is the failure report"
)]

mod support;

mod dispatch;
mod hub;
mod identity;
mod playlist;
mod resolve;
mod room;
