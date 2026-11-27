//! bakawatch storage layer: the Valkey backend, the SQL backend (SeaORM),
//! and the repos the rest of the workspace programs against.
//!
//! Split out of the single-crate layout: everything here depends on
//! [`bakawatch_schema`] and [`bakawatch_telemetry`] only, never on the other
//! crates.
//!
//! * [`store`]: the [`Store`] handle with one concrete repo struct per
//!   repository (`accounts`, `identities`, `rooms`, `audit`, `admin`,
//!   `throttles`, `live`, `leases`, `tokens`, `media`, `sessions`). Each repo
//!   holds the inner Valkey and SQL handles it needs and exposes inherent
//!   methods; callers take the concrete repo type, never a trait.
//! * [`valkey`]: the Valkey [`Store`](valkey::Store), key builders, and
//!   timeouts, plus its inherent blocks (the per-user session index, the
//!   login throttle counters, the lease and lock scripts).
//! * [`sql`]: the SeaORM [`SqlStore`](sql::SqlStore) (SQLite and Postgres).
//!   Its methods are crate-private; the repos are the public surface.
//! * [`repos`]: one module per repo, each holding its record and row types,
//!   its pure helpers and constants, and the methods handlers call.
//! * [`config`]: startup configuration shared by the server and the CLI.
//!
//! The storage behaviour suite (`sql::contract`, test-only) lives under
//! [`sql`] with the backend it exercises.
//!
//! I/O lives here: Valkey commands and SQL queries. Pure policy (throttle
//! evaluation in `bakawatch-api`, admin decision logic in
//! `bakawatch-auth`, session bookkeeping in `bakawatch-api`) stays with its
//! callers.

pub mod config;
pub mod repos;
pub mod sql;
pub mod store;
// Test-only behind `test-helpers`: integration tests connect
// through these helpers, and so do some crates' unit tests (via their own
// dev-dependencies). Never enabled by `[dependencies]`, so release builds
// never contain this module.
#[cfg(any(test, feature = "test-helpers"))]
#[allow(
    clippy::expect_used,
    reason = "test helper modules panic on setup failure by design"
)]
pub mod test_helpers;
pub mod valkey;

pub use store::Store;
