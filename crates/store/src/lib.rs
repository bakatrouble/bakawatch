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
//! * [`repos`]: row types and the pure helpers of each repository.
//! * [`leases`], [`room_state`], [`throttle`], [`tokens`], [`media`],
//!   [`seams`], [`admin`], [`cli_admin`]: the per-area types and constants,
//!   next to the Valkey and SQL methods that serve them.
//! * [`contract`]: the storage behaviour suite the SQL backend runs in its
//!   own tests.
//!
//! I/O lives here: Valkey commands and SQL queries. Pure policy (throttle
//! evaluation in `bakawatch-api`, admin decision logic in
//! `bakawatch-auth`, session bookkeeping in `bakawatch-api`) stays with its
//! callers.

pub mod admin;
pub mod cli_admin;
pub mod config;
// Test-only behind `test-helpers`: the storage contract drives the SQL
// backend's crate-private methods, so it cannot live in an external test
// crate. Its checks are in `contract_checks` and `contract_rename`.
#[cfg(any(test, feature = "test-helpers"))]
pub mod contract;
#[cfg(any(test, feature = "test-helpers"))]
mod contract_checks;
#[cfg(any(test, feature = "test-helpers"))]
mod contract_rename;
mod json_codec;
pub mod leases;
pub mod media;
pub mod password;
pub mod publish;
pub mod repos;
pub mod room_state;
pub mod slugs;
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
pub mod throttle;
pub mod tokens;
pub mod valkey;

pub use cli_admin::CreateResult;
pub use repos::rooms::{RenameOutcome, RoomRegistration};
pub use repos::{accounts, identities, rooms};
pub use room_state::{CasOutcome, LockedUpdate, RoomStoreError};
pub use store::Store;
pub use throttle::ThrottleSnapshot;
