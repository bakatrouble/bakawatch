//! The `accounts` table: one row per account (`user:{uid}` in Valkey).
//!
//! The uid is the primary key; `username_lower` carries a unique index so
//! the first claim wins case-insensitively while `username` keeps the
//! display case.

use sea_orm::entity::prelude::*;

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq)]
#[sea_orm(table_name = "accounts")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub uid: String,
    pub username: String,
    pub username_lower: String,
    pub display_name: Option<String>,
    pub password_hash: String,
    pub site_role: String,
    pub disabled: bool,
    pub created_at: String,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
