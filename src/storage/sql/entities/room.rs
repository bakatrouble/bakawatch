//! The `rooms` table: one row per durable room (SYNC-186).
//!
//! The internal `id` is the primary key (immutable); `slug` carries a unique
//! index for the public handle. No `state_json`, no `empty_since_ms`, no
//! `updated_at`: live state (playlist, presence, empty age, action log)
//! lives in Valkey under the internal id, and `created_at` is the only clock
//! here.

use sea_orm::entity::prelude::*;

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq)]
#[sea_orm(table_name = "rooms")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: String,
    #[sea_orm(unique)]
    pub slug: String,
    pub owner_id: String,
    /// `"user"` or `"anonymous"`.
    pub owner_kind: String,
    pub permanent: bool,
    pub display_name: Option<String>,
    pub created_at: i64,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
