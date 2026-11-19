//! The `identities` table: one row per OIDC link
//! (`user:identity:{provider}:{sub}` in Valkey).
//!
//! `(provider, subject)` is the composite primary key pointing at an
//! account uid; `uid` has a secondary index for the per-account listing
//! and unlink. The `local` login method is derived from the password
//! hash, never stored here.

use sea_orm::entity::prelude::*;

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq)]
#[sea_orm(table_name = "identities")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub provider: String,
    #[sea_orm(primary_key, auto_increment = false)]
    pub subject: String,
    pub uid: String,
    pub created_at: String,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
