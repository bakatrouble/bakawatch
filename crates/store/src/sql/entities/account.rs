//! The `accounts` table: one row per account (`user:{uid}` in Valkey).
//!
//! The uid is the primary key; `username_lower` carries a unique index so
//! the first claim wins case-insensitively while `username` keeps the
//! display case. An account owns its identities; the foreign key in
//! `identities.uid` cascades on delete.

use sea_orm::entity::prelude::*;

use crate::repos::accounts::StoredAccount;
use bakawatch_schema::room::SiteRole;
use sea_orm::prelude::TimeDateTimeWithTimeZone;

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq)]
#[sea_orm(table_name = "accounts")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub uid: String,
    pub username: String,
    pub username_lower: String,
    pub display_name: Option<String>,
    pub password_hash: String,
    /// `user` or `admin`.
    pub site_role: SiteRole,
    pub disabled: bool,
    /// Account creation (`timestamp with time zone`).
    pub created_at: TimeDateTimeWithTimeZone,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    /// OIDC links of this account (`identities.uid` -> `accounts.uid`,
    /// `ON DELETE CASCADE`).
    #[sea_orm(has_many = "super::identity::Entity")]
    Identities,
}

impl Related<super::identity::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Identities.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}

impl From<Model> for StoredAccount {
    fn from(row: Model) -> Self {
        Self {
            uid: row.uid,
            username: row.username,
            display_name: row.display_name.filter(|name| !name.is_empty()),
            password_hash: row.password_hash,
            site_role: row.site_role,
            disabled: row.disabled,
            created_at: row.created_at,
        }
    }
}
