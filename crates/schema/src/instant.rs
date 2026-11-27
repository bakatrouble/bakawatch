//! Instants: the wall-clock times the room record, the accounts, and the wire
//! carry.
//!
//! An instant is a [`time::OffsetDateTime`]. Its wire form is RFC 3339 text
//! (`time::serde::rfc3339`; the optional fields use `time::serde::rfc3339::option`),
//! and the store's date-time columns hold the same value.
//!
//! The realtime engine reads its clock as unix milliseconds, because its
//! playback and wait arithmetic is integer millis. Every instant it stamps
//! onto the record goes through [`from_unix_millis`], which is exact to the
//! millisecond, so the stored and the sent value round-trip unchanged.

use time::{Date, OffsetDateTime, Time};

/// The instant of a unix-millis clock reading, in UTC.
///
/// Exact to the millisecond. A reading outside the representable range clamps
/// to the earliest or latest date (the clock never reaches it in practice; the
/// clamp keeps the function total).
#[must_use]
pub fn from_unix_millis(ms: i64) -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp_nanos(i128::from(ms) * 1_000_000).unwrap_or(if ms < 0 {
        OffsetDateTime::new_utc(Date::MIN, Time::MIDNIGHT)
    } else {
        OffsetDateTime::new_utc(Date::MAX, Time::MAX)
    })
}
