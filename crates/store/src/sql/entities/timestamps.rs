//! Typed timestamps of the entity columns.
//!
//! Both types are transparent wrappers over the stored value: they map onto
//! the existing column through SeaORM's own value traits (`DeriveValueType`),
//! so the database sees exactly the integer or text it saw before.
//!
//! * [`UnixMillis`] — a `BIGINT` holding unix milliseconds.
//! * [`UnixSeconds`] — a `TEXT` holding unix seconds as a decimal string.

use sea_orm::entity::prelude::*;

/// Unix time in milliseconds, stored as `BIGINT` (`rooms` timestamps).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, DeriveValueType)]
pub struct UnixMillis(pub i64);

/// Unix time in seconds, stored as decimal `TEXT` (`accounts.created_at`,
/// `identities.created_at`).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, DeriveValueType)]
pub struct UnixSeconds(pub String);

impl UnixMillis {
    /// The stored integer.
    #[must_use]
    pub fn get(self) -> i64 {
        self.0
    }
}

impl UnixSeconds {
    /// The stored decimal string.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}
