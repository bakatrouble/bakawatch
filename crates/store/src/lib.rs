//! bakasync storage layer: repository traits, the Valkey backend, and the
//! SQL backend (SeaORM).
//!
//! Split out of the `bakasync` monolith (SYNC-205 step 4): everything here
//! depends on [`bakasync_domain`] only, never on the monolith. The monolith
//! (`bakasync`) re-exports these items from their original
//! `bakasync::storage::*` paths, so callers and tests keep working.
//!
//! * Repository traits ([`AccountRepo`], [`IdentityRepo`], [`RoomRegistry`],
//!   [`AuditLog`], [`LiveRoomState`]): the durable seams handlers program
//!   against. [`contract`] is the shared behaviour suite every SQL backend
//!   must pass.
//! * [`valkey`]: the Valkey [`Store`](valkey::Store), key builders, and
//!   timeouts, plus the [`Store`](valkey::Store) impls of the domain traits
//!   (`AccountStore`, `OidcStore`, `PasswordStore`, `TokenStore`,
//!   `LockBackend`, `LeaseBackend`) and the room-state CAS helpers
//!   ([`room_state`]) — inherent `impl Store` blocks and trait impls must
//!   live in the defining crate, so they moved with the type.
//! * [`sql`]: the SeaORM [`SqlStore`](sql::SqlStore) (SQLite and Postgres)
//!   implementing every repository trait.
//! * [`admin`], [`cli_admin`], [`throttle`]: the storage-facing backend
//!   seams (`AdminBackend`, CLI `AdminStore`, `ThrottleStore`) the storage
//!   backends implement for both Valkey and SQL, so neither backend reaches
//!   back into the monolith.
//!
//! I/O lives here: Valkey commands and SQL queries. Pure policy (throttle
//! evaluation, admin decision logic, session bookkeeping) stays in the
//! monolith, generic over these traits.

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
pub mod password;
pub mod repos;
pub mod room_state;
pub mod sql;
// Test-only behind `test-helpers` (SYNC-223): integration tests connect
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
pub use repos::accounts::AccountRepo;
pub use repos::audit::AuditLog;
pub use repos::identities::IdentityRepo;
pub use repos::rooms::{
    LiveRoomState, RENAME_ROOM_SCRIPT, RenameOutcome, RoomRegistration, RoomRegistry,
};
pub use repos::{accounts, audit, identities, rooms};
pub use room_state::{CasOutcome, RoomStoreError};
pub use throttle::{ThrottleSnapshot, ThrottleStore};
