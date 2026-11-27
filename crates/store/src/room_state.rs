//! Room-record persistence bits shared by both halves: the error and CAS
//! outcome types every record path reports through. The revision CAS script
//! lives in [`valkey::scripts`](crate::valkey::scripts).
//!
//! The storage itself lives in the store's room-record module: the durable
//! half in SQL, the ephemeral half in the `room:{id}:state` Valkey key.
//! Nothing here touches an inner handle.

use bakawatch_schema::room::RoomState;
use thiserror::Error;

/// Errors from room-record persistence.
#[derive(Debug, Error)]
pub enum RoomStoreError {
    /// The underlying Valkey command failed.
    #[error(transparent)]
    Store(#[from] crate::valkey::StoreError),
    /// The stored JSON did not serialize or parse.
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

impl From<crate::sql::SqlStoreError> for RoomStoreError {
    fn from(err: crate::sql::SqlStoreError) -> Self {
        match err {
            crate::sql::SqlStoreError::Valkey(err) => Self::Store(err),
            crate::sql::SqlStoreError::Json(err) => Self::Json(err),
            other => Self::Store(crate::valkey::StoreError::client_detail(
                "room record",
                other.to_string(),
            )),
        }
    }
}

/// Outcome of a room-record compare-and-set.
#[derive(Debug)]
pub enum CasOutcome {
    /// The expected revision matched; carries the stored record back.
    Applied(RoomState),
    /// Another writer won; carries the current record when it parses.
    Conflict(Option<RoomState>),
    /// The durable row is absent (deleted between the read and the CAS).
    Missing,
}

/// Outcome of [`LiveRoomsRepo::update_locked`](crate::repos::LiveRoomsRepo::update_locked):
/// the mutation ran against the record read under the room's commit lock.
#[derive(Debug)]
pub enum LockedUpdate<T, E> {
    /// Stored (or unchanged): the saved record and the mutation's value.
    Applied(Box<bakawatch_schema::room::RoomState>, T),
    /// The room has no durable row.
    NotFound,
    /// The mutation refused the write; nothing was stored.
    Refused(E),
    /// The fence or the lock moved before the commit (only when a holder's
    /// lock expired). Nothing was stored; the caller may run the mutation again.
    Conflict,
    /// The room's commit lock stayed busy for the whole wait. Nothing was stored.
    Busy,
}
