#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test code: a panic is the failure report"
)]

mod leases;
mod room_lock;
mod room_state;
mod slugs;
mod sql;
mod tokens;
mod valkey;
