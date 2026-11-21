//! The `rooms` table: one row per durable room (`room:{id}:state`).
//!
//! The slug is the primary key; the extracted columns serve the owner
//! listing and the sweep lookup, while `state_json` carries the full
//! room record (TEXT, never a JSON column type) so reads round-trip
//! exactly like the Valkey JSON.

use sea_orm::entity::prelude::*;

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq)]
#[sea_orm(table_name = "rooms")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub slug: String,
    pub owner_id: String,
    /// `"user"` or `"anonymous"`.
    pub owner_kind: String,
    pub permanent: bool,
    pub display_name: Option<String>,
    pub empty_since_ms: Option<i64>,
    pub state_json: String,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
