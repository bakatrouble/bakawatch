//! The `rooms` table: one row per durable room (the slug is the primary key).
//!
//! Every scalar of the durable half is a column: owner and creator (the
//! owner pair is not a foreign key, because an anonymous owner is a browser
//! id, not an account), the display settings, the join-password record, the
//! admission and role settings, the revisions, and the empty-since mark the
//! sweeper filters on. The SponsorBlock settings are the native JSON column
//! [`SponsorBlockJson`]. Roles and playlist items (and their chapter and
//! segment rows) live in the child tables, which reference this row with
//! `ON UPDATE CASCADE` and `ON DELETE CASCADE`.

use sea_orm::entity::prelude::*;

use bakawatch_schema::room::{Creator, DurableRoom, OwnerKind, Role, RoomSecurity};

use super::sponsor_block::SponsorBlockJson;
use super::{rust_int, sql_int};
use crate::sql::SqlStoreError;

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq)]
#[sea_orm(table_name = "rooms")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub slug: String,
    pub owner_id: String,
    /// `user` or `anonymous`.
    pub owner_kind: OwnerKind,
    /// When the owner last changed.
    pub owner_updated_at: TimeDateTimeWithTimeZone,
    pub creator_id: String,
    /// `user` or `anonymous`.
    pub creator_kind: OwnerKind,
    pub youtube_iframe: Option<bool>,
    /// `SponsorBlockSettings` as native JSON; `NULL` means the defaults.
    #[sea_orm(column_type = "JsonBinary")]
    pub sponsor_block: Option<SponsorBlockJson>,
    pub display_name: Option<String>,
    pub permanent: bool,
    /// When the room last became empty; `NULL` while occupied.
    pub empty_since: Option<TimeDateTimeWithTimeZone>,
    pub join_password_enabled: bool,
    /// When the join password last changed.
    pub join_password_updated_at: Option<TimeDateTimeWithTimeZone>,
    /// PHC-format argon2id hash of the join password.
    pub join_password_hash: Option<String>,
    pub join_password_salt: Option<String>,
    pub admission_version: i64,
    /// `owner`, `moderator`, or `guest`.
    pub default_join_role: Role,
    /// Durable CAS fence, bumped on every durable write.
    pub revision: i64,
    /// When the room was created.
    pub created_at: TimeDateTimeWithTimeZone,
    /// The room instance id (a uuid, fixed at creation, kept across renames).
    /// `TextUuid` keeps it a parsed uuid in memory and canonical text in the
    /// `TEXT` column on both backends.
    pub instance_id: TextUuid,
    /// When the room was last written durably.
    pub updated_at: TimeDateTimeWithTimeZone,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    /// Participant roles (`room_roles.slug` -> `rooms.slug`).
    #[sea_orm(has_many = "super::room_role::Entity")]
    RoomRoles,
    /// Durable playlist items (`playlist_items.slug` -> `rooms.slug`).
    #[sea_orm(has_many = "super::playlist_item::Entity")]
    PlaylistItems,
}

impl Related<super::room_role::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::RoomRoles.def()
    }
}

impl Related<super::playlist_item::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::PlaylistItems.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}

impl Model {
    /// The `rooms` row of `record` at `revision`.
    #[must_use]
    pub fn from_record(record: &DurableRoom, revision: i64) -> Self {
        Self {
            slug: record.room_id.clone(),
            owner_id: record.owner_id.clone(),
            owner_kind: record.owner_kind,
            owner_updated_at: record.owner_updated_at,
            creator_id: record.creator.id.clone(),
            creator_kind: record.creator.kind,
            youtube_iframe: record.youtube_iframe,
            sponsor_block: record.sponsor_block.clone().map(SponsorBlockJson::from),
            display_name: record.display_name.clone(),
            permanent: record.permanent,
            empty_since: record.empty_since,
            join_password_enabled: record.room_security.join_password_enabled,
            join_password_updated_at: record.room_security.join_password_updated_at,
            join_password_hash: record.room_security.join_password_hash.clone(),
            join_password_salt: record.room_security.join_password_salt.clone(),
            admission_version: sql_int(record.room_security.admission_version),
            default_join_role: record.room_security.default_join_role,
            revision,
            created_at: record.created_at,
            instance_id: TextUuid(record.instance_id),
            updated_at: record.updated_at,
        }
    }

    /// The record's creator and join security. The caller attaches the child
    /// rows' playlist and roles.
    pub fn record_parts(&self) -> Result<(Creator, RoomSecurity), SqlStoreError> {
        let creator = Creator {
            id: self.creator_id.clone(),
            kind: self.creator_kind,
        };
        let security = RoomSecurity {
            join_password_enabled: self.join_password_enabled,
            join_password_updated_at: self.join_password_updated_at,
            admission_version: rust_int(self.admission_version, "admission version")?,
            default_join_role: self.default_join_role,
            join_password_hash: self.join_password_hash.clone(),
            join_password_salt: self.join_password_salt.clone(),
        };
        Ok((creator, security))
    }
}
