//! The `identities` table: one row per OIDC link
//! (`user:identity:{provider}:{sub}` in Valkey).
//!
//! `(provider, subject)` is the composite primary key pointing at an
//! account uid; `uid` has a secondary index for the per-account listing
//! and unlink. The `local` login method is derived from the password
//! hash, never stored here.

use sea_orm::entity::prelude::*;

use crate::repos::admin::IdentityLink;

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq)]
#[sea_orm(table_name = "identities")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub provider: String,
    #[sea_orm(primary_key, auto_increment = false)]
    pub subject: String,
    pub uid: String,
    /// Link time (`timestamp with time zone`).
    pub created_at: TimeDateTimeWithTimeZone,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    /// The account this link signs in (`identities.uid` -> `accounts.uid`,
    /// `ON DELETE CASCADE`).
    #[sea_orm(
        belongs_to = "super::account::Entity",
        from = "Column::Uid",
        to = "super::account::Column::Uid"
    )]
    Account,
}

impl Related<super::account::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Account.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}

impl From<Model> for IdentityLink {
    fn from(row: Model) -> Self {
        Self {
            provider: row.provider,
            linked_at: row.created_at,
        }
    }
}
