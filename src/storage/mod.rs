//! Durable-metadata repositories (SYNC-162).
//!
//! Repository traits for the account, identity, room-index, and audit
//! records that are durable today in Valkey, so a SQL backend (SYNC-163
//! SeaORM/SQLite, SYNC-165 Postgres) can be added behind the same seams.
//! [`Store`](crate::store::Store) implements every trait here by wrapping
//! the existing Valkey helpers and Lua scripts (nothing is moved or
//! rewritten); the in-process `KevyStore` test backend implements them in
//! `tests/support` the same way. Handlers depend on these traits, never on
//! Valkey types ([`StoreError`](crate::store::StoreError) is the only
//! backend error named, and only as an associated type).
//!
//! * [`AccountRepo`](accounts::AccountRepo): account rows.
//! * [`IdentityRepo`](identities::IdentityRepo): OIDC identity links.
//! * [`RoomRegistry`](rooms::RoomRegistry): durable room index entries.
//! * [`AuditLog`](audit::AuditLog): admin audit records.
//! * [`contract`]: the shared behaviour suite every backend must pass.

pub mod accounts;
pub mod audit;
pub mod contract;
mod contract_rename;
pub mod identities;
pub mod rooms;
pub mod sql;

pub use accounts::AccountRepo;
pub use audit::AuditLog;
pub use identities::IdentityRepo;
pub use rooms::{LiveRoomState, RENAME_ROOM_SCRIPT, RenameOutcome, RoomRegistration, RoomRegistry};

/// Compile-time wiring check: the Valkey [`Store`](crate::store::Store)
/// implements every repository trait, so the server states (`AuthState`,
/// `OidcState`, `MyRoomsState`, `AdminState`, …) keep working unchanged.
#[allow(dead_code)]
fn _store_implements_repositories<T>()
where
    T: AccountRepo + IdentityRepo + RoomRegistry + AuditLog,
{
}

#[allow(dead_code)]
fn _valkey_wiring() {
    _store_implements_repositories::<crate::store::Store>();
}
