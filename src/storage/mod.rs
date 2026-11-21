//! Durable-metadata repositories (SYNC-162, SQL-only since SYNC-187).
//!
//! Repository traits for the account, identity, room-index, and audit
//! records that are durable in SQL (SeaORM/SQLite, Postgres), so every
//! backend proves the same behaviour through the shared suite.
//! [`SqlStore`](sql::SqlStore) implements every trait here; the
//! in-process `KevyStore` test backend implements them in
//! `tests/support` the same way. Handlers depend on these traits, never
//! on backend types. [`Store`](crate::storage::valkey::Store) keeps the
//! room registry ([`RoomRegistry`]) plus the Valkey-backed account,
//! session, and admin helpers the SQL store delegates its ephemeral
//! halves to.
//!
//! * [`AccountRepo`](accounts::AccountRepo): account rows.
//! * [`IdentityRepo`](identities::IdentityRepo): OIDC identity links.
//! * [`RoomRegistry`](rooms::RoomRegistry): durable room index entries.
//! * [`AuditLog`](audit::AuditLog): admin audit records.
//! * [`contract`]: the shared behaviour suite every SQL backend must pass.
//! * [`valkey`]: Valkey connection, key builders, and timeouts
//!   ([`Store`](valkey::Store)); implements [`RoomRegistry`].

pub mod accounts;
pub mod audit;
pub mod contract;
mod contract_rename;
pub mod identities;
pub mod rooms;
pub mod sql;
pub mod valkey;

pub use accounts::AccountRepo;
pub use audit::AuditLog;
pub use identities::IdentityRepo;
pub use rooms::{LiveRoomState, RENAME_ROOM_SCRIPT, RenameOutcome, RoomRegistration, RoomRegistry};
