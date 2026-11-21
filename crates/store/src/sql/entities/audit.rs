//! The `audit` table: one row per admin audit entry (`audit:admin`).
//!
//! The autoincrement id keeps the append order; `entry` is the opaque
//! JSON string, oldest-first exactly like the Valkey list.

use sea_orm::entity::prelude::*;

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq)]
#[sea_orm(table_name = "audits")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i64,
    pub entry: String,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
