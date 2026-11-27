//! SeaORM entities for the SQL metadata backend (SQLite, Postgres).
//!
//! Column types stay portable: text, boolean, big integers, doubles for the
//! item durations, and native JSON for `rooms.sponsor_block` (`jsonb` on
//! Postgres, a `jsonb_text`-declared text-affinity column on SQLite).
//! Timestamps are `timestamp with time zone` columns, typed as sea-orm's
//! `TimeDateTimeWithTimeZone`, which is the `time::OffsetDateTime` the domain
//! holds, so no conversion sits between the row and the record. Fixed-set
//! text columns carry the domain enums of `bakawatch-schema`.

pub mod account;
pub mod audit;
pub mod identity;
pub mod playlist_chapter;
pub mod playlist_item;
pub mod playlist_segment;
pub mod room;
pub mod room_role;
pub mod sponsor_block;

use super::SqlStoreError;

/// Unsigned domain value to its signed column value (saturating: no room
/// reaches the bound, and a wrapped value would be worse).
pub(super) fn sql_int(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

/// A signed column value back to its unsigned domain value.
pub(super) fn rust_int(value: i64, what: &str) -> Result<u64, SqlStoreError> {
    u64::try_from(value).map_err(|_| SqlStoreError::Corrupt(format!("{what} is negative")))
}
