//! The `rooms` table: one row per durable room.
//!
//! The slug is the primary key; the extracted columns serve the owner
//! listing and the sweep lookup, while `state_json` carries the durable
//! half of the room record (`DurableRoom`, TEXT). The ephemeral half lives
//! in Valkey.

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
    /// Durable CAS fence, bumped on every durable write.
    pub revision: i64,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
