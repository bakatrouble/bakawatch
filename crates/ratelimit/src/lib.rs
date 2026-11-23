//! Rate-limiting primitives: HTTP governor layers and WS per-`(room, user)` buckets.
//!
//! HTTP routes get `tower-governor` layers from [`http`]; WS handlers get
//! in-process per-`(room, user)` GCRA buckets from [`room`]; key types and
//! key extractors live in [`keys`]; rejection counters live in [`metrics`].
//! Denial-to-response mapping stays in `bakawatch-api` (the crate takes an
//! error-handler callback instead of depending on the API layer).
//!
//! Fail-closed everywhere: a request that cannot be keyed is denied, and the
//! in-process WS buckets have no I/O to fail. WS buckets are per-process by
//! design: a single node holds no Valkey pub/sub.

// See the crate `Cargo.toml [lints]`: test code may unwrap/expect freely,
// while production builds warn on panicking helpers.
#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::dbg_macro,
        clippy::todo,
        clippy::unimplemented
    )
)]

pub mod http;
pub mod keys;
pub mod metrics;
pub mod room;

use std::num::NonZeroU32;

/// `NonZeroU32` from a documented rate-limit literal. The match evaluates at
/// compile time in `const` initializers, so a zero literal fails the build
/// instead of panicking at runtime; every call site below goes through a
/// `const`, never a runtime value.
#[must_use]
pub const fn nonzero(value: u32) -> NonZeroU32 {
    match NonZeroU32::new(value) {
        Some(v) => v,
        None => panic!("rate-limit constant must be nonzero"),
    }
}
