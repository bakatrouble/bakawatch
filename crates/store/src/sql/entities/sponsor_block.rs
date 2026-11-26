//! The typed value of the `rooms.sponsor_block` JSON column.
//!
//! The column is native JSON on Postgres (`jsonb`) and text-affinity JSON on
//! SQLite; [`SponsorBlockJson`] derives `FromJsonQueryResult`, so SeaORM
//! serializes and deserializes it in both directions and the entity field
//! carries the settings type itself.

use bakawatch_schema::room::SponsorBlockSettings;
use sea_orm::FromJsonQueryResult;
use serde::{Deserialize, Serialize};

/// `SponsorBlockSettings` as the JSON value of the column.
///
/// The wrapper is serde-transparent: the stored object is exactly the
/// settings' own JSON (`{"enabled":...,"categories":{...}}`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, FromJsonQueryResult)]
#[serde(transparent)]
pub struct SponsorBlockJson(pub SponsorBlockSettings);

impl From<SponsorBlockSettings> for SponsorBlockJson {
    fn from(settings: SponsorBlockSettings) -> Self {
        Self(settings)
    }
}

impl From<SponsorBlockJson> for SponsorBlockSettings {
    fn from(value: SponsorBlockJson) -> Self {
        value.0
    }
}
