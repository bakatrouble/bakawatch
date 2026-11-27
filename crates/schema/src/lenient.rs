//! Lenient optional fields: a value of the wrong type reads as absent instead
//! of failing the whole message, so one bad field does not drop a message.

use serde::Deserialize;

/// A field that reads as `None` when it is absent, `null`, or not a `T`.
///
/// Use with `#[serde(default, deserialize_with = "crate::lenient::opt_lenient")]`.
/// The field's type fixes `T`.
#[allow(
    clippy::unnecessary_wraps,
    reason = "serde `deserialize_with` requires a `Result` return."
)]
pub fn opt_lenient<'de, T, D>(deserializer: D) -> Result<Option<T>, D::Error>
where
    T: Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    Ok(Option::<T>::deserialize(deserializer).unwrap_or(None))
}
