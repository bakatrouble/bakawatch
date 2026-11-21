//! Storage re-exports (SYNC-205 step 4: `bakasync-store` crate).
//!
//! The storage layer — the repository traits, the Valkey backend, and the
//! SQL backend (SeaORM) — lives in the `bakasync-store` crate, which
//! depends on `bakasync-domain` only. This module re-exports it so the
//! existing `crate::storage::*` paths (handlers, tests, and the
//! in-process `KevyStore` backend) keep working unchanged.

pub use bakasync_store::{
    AccountRepo, AdminBackend, AuditLog, CasOutcome, CliAdminStore, CreateResult, IdentityRepo,
    LiveRoomState, RENAME_ROOM_SCRIPT, RenameOutcome, RoomRegistration, RoomRegistry,
    RoomStoreError, ThrottleSnapshot, ThrottleStore, accounts, admin, audit, cli_admin, contract,
    identities, leases, password, room_state, rooms, sql, throttle, tokens, valkey,
};
