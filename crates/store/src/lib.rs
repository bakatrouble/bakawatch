//! bakawatch storage layer: repository traits, the Valkey backend, and the
//! SQL backend (SeaORM).
//!
//! Split out of the single-crate layout: everything here depends on
//! [`bakawatch_schema`] and [`bakawatch_telemetry`] only, never on the other
//! crates.
//!
//! * Repository traits
//!   ([`AccountRepo`](repos::accounts::AccountRepo),
//!   [`AccountStore`](repos::accounts::AccountStore),
//!   [`OidcStore`](repos::identities::OidcStore), [`IdentityRepo`],
//!   [`RoomRegistry`], [`AuditLog`], [`LiveRoomState`]):
//!   the durable seams handlers program against, with their row types and
//!   key helpers. [`contract`] is the shared behaviour suite every SQL
//!   backend must pass.
//! * [`store`]: the [`Store`] handle with one repo struct per repository;
//!   the repos hold the inner Valkey and SQL handles and implement the
//!   traits, so callers never touch a backend directly.
//! * [`valkey`]: the Valkey [`Store`](valkey::Store), key builders, and
//!   timeouts, plus its inherent blocks (the per-user session index) and the
//!   trait impls it owns (`TokenStore`, `LockBackend`, `LeaseBackend`,
//!   `AdminSessions`). Account rows and OIDC links live in SQL only.
//! * [`leases`]: the extract-lock/resolve-lease seams and their TTL math,
//!   next to the `Store` impls.
//! * [`room_state`]: the room-record error and CAS outcome types, and the
//!   revision CAS script the ephemeral half runs.
//! * [`sql`]: the SeaORM [`SqlStore`](sql::SqlStore) (SQLite and Postgres)
//!   implementing every repository trait.
//! * [`admin`], [`cli_admin`], [`throttle`]: the storage-facing backend
//!   seams — admin accounts and the CLI `AdminStore` (SQL), admin sessions
//!   (Valkey), admin room listings (the registry), and `ThrottleStore`
//!   (Valkey).
//!
//! I/O lives here: Valkey commands and SQL queries. Pure policy (throttle
//! evaluation in `bakawatch-api`, admin decision logic in the binary's
//! `cli::admin`, session bookkeeping in `bakawatch-api`) stays with its
//! callers, generic over these traits.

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

pub mod admin;
pub mod cli_admin;
pub mod contract;
mod contract_checks;
mod contract_rename;
pub mod leases;
pub mod media;
pub mod password;
pub mod repos;
pub mod room_state;
pub mod seams;
pub mod sql;
pub mod store;
// Test-only behind `test-helpers`: integration tests connect
// through these helpers, and so do some crates' unit tests (via their own
// dev-dependencies). Never enabled by `[dependencies]`, so release builds
// never contain this module.
#[cfg(any(test, feature = "test-helpers"))]
#[allow(clippy::expect_used)]
pub mod test_helpers;
pub mod throttle;
pub mod tokens;
pub mod valkey;

pub use cli_admin::{AdminStore as CliAdminStore, CreateResult};
pub use repos::audit::AuditLog;
pub use repos::identities::IdentityRepo;
pub use repos::rooms::{LiveRoomState, RenameOutcome, RoomRegistration, RoomRegistry};
pub use repos::{accounts, audit, identities, rooms};
pub use room_state::{CasOutcome, RoomStoreError};
pub use store::Store;
pub use throttle::{ThrottleSnapshot, ThrottleStore};
pub mod publish;
pub mod slugs;
