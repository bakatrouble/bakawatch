//! Tri-state serde field: absent, explicit `null`, and a value.
//!
//! A PATCH field needs three states: absent leaves the stored value alone,
//! `null` clears it, and a value sets it. [`opt_opt`] reads them as
//! `None`, `Some(None)` and `Some(Some(_))`. Use it with
//! `#[serde(default, deserialize_with = "crate::tri_state::opt_opt")]`.
//!
//! Strict: a present value of the wrong type is a decode error, not an
//! absent field. The HTTP handler maps that to `invalid_payload`.

use serde::{Deserialize, Deserializer};

/// Absent reads as `None` (serde's `default`); present-null reads as
/// `Some(None)`; any other value decodes as `Some(Some(_))`.
#[allow(
    clippy::option_option,
    reason = "serde three-state field (absent/null/value); the standard Option<Option<T>> pattern."
)]
pub fn opt_opt<'de, T, D>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: Deserializer<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}
