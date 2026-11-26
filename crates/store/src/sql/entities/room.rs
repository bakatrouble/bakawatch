//! The `rooms` table: one row per durable room (the slug is the primary key).
//!
//! Every scalar of the durable half is a column: owner and creator (the
//! owner pair is not a foreign key, because an anonymous owner is a browser
//! id, not an account), the display settings, the join-password record, the
//! admission and role settings, the revisions, and the empty-since mark the
//! sweeper filters on. Only the SponsorBlock settings stay one JSON text
//! column. Roles, playlist items, and their chapter and segment rows live in
//! the child tables, which reference this row with `ON UPDATE CASCADE` and
//! `ON DELETE CASCADE`.

use sea_orm::entity::prelude::*;

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq)]
#[sea_orm(table_name = "rooms")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub slug: String,
    pub owner_id: String,
    /// `"user"` or `"anonymous"`.
    pub owner_kind: String,
    /// Unix millis of the last ownership change.
    pub owner_updated_at: i64,
    pub creator_id: String,
    /// `"user"` or `"anonymous"`.
    pub creator_kind: String,
    pub youtube_iframe: Option<bool>,
    /// `SponsorBlockSettings` as JSON; `NULL` means the defaults.
    pub sponsor_block: Option<String>,
    pub display_name: Option<String>,
    pub permanent: bool,
    /// Unix millis when the room last became empty; `NULL` while occupied.
    pub empty_since_ms: Option<i64>,
    pub join_password_enabled: bool,
    pub join_password_updated_at: Option<i64>,
    /// PHC-format argon2id hash of the join password.
    pub join_password_hash: Option<String>,
    pub join_password_salt: Option<String>,
    pub admission_version: i64,
    /// `owner`, `moderator`, or `guest`.
    pub default_join_role: String,
    pub structural_revision: i64,
    /// Durable CAS fence, bumped on every durable write.
    pub revision: i64,
    /// Unix millis of room creation.
    pub created_at: i64,
    /// Unix millis of the last durable write.
    pub updated_at: i64,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
