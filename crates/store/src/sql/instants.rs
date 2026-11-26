//! The store boundary for timestamps.
//!
//! The domain keeps its own numbers: unix millis for the room record
//! (`createdAt`, `updatedAt`, `emptySinceMs`, ...) and unix seconds for the
//! account, identity, and audit times. The columns hold date-times
//! (`timestamp with time zone` on Postgres; RFC 3339 text on SQLite, see
//! the schema doc). Every conversion between the two is in this module, so
//! the rest of the store never touches the representation.
//!
//! Millisecond values round-trip exactly: a unix-millis value is an instant
//! with a whole number of milliseconds, and both backends keep that precision.

use sea_orm::prelude::TimeDateTimeWithTimeZone;
use time::OffsetDateTime;

use super::SqlStoreError;

/// A unix-millis domain value as a column date-time (UTC).
pub(crate) fn from_millis(ms: i64) -> Result<TimeDateTimeWithTimeZone, SqlStoreError> {
    OffsetDateTime::from_unix_timestamp_nanos(i128::from(ms) * 1_000_000)
        .map_err(|_| SqlStoreError::Corrupt(format!("timestamp {ms} ms is out of range")))
}

/// A column date-time as unix millis (the domain value).
pub(crate) fn to_millis(at: TimeDateTimeWithTimeZone) -> i64 {
    i64::try_from(at.unix_timestamp_nanos() / 1_000_000).unwrap_or(i64::MAX)
}

/// A unix-seconds domain value as a column date-time (UTC).
pub(crate) fn from_secs(secs: i64) -> Result<TimeDateTimeWithTimeZone, SqlStoreError> {
    OffsetDateTime::from_unix_timestamp(secs)
        .map_err(|_| SqlStoreError::Corrupt(format!("timestamp {secs} s is out of range")))
}

/// A column date-time as unix seconds (the domain value; sub-second digits are
/// dropped, which the seconds-valued columns never carry).
pub(crate) fn to_secs(at: TimeDateTimeWithTimeZone) -> i64 {
    at.unix_timestamp()
}

/// A seconds-as-text domain value (`created_at` on the wire and in the
/// `StoredAccount` row) as a column date-time.
pub(crate) fn from_secs_text(text: &str) -> Result<TimeDateTimeWithTimeZone, SqlStoreError> {
    let secs: i64 = text
        .parse()
        .map_err(|_| SqlStoreError::Corrupt(format!("timestamp {text:?} is not unix seconds")))?;
    from_secs(secs)
}
