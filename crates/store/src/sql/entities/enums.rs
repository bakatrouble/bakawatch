//! Fixed-set text columns as Rust enums.
//!
//! Every type here derives `DeriveActiveEnum` with an explicit string value,
//! so the stored text is exactly what the migrations and the code write
//! (`user`, `remote_url`, `music_offtopic`, ...), never the variant name.
//! The domain types live in `bakawatch-schema` and never see SeaORM; the
//! `From`/`TryFrom` conversions sit next to each enum.

use bakawatch_schema::room::{OwnerKind, Role};
use sea_orm::entity::prelude::*;

/// `rooms.owner_kind` and `rooms.creator_kind`: `user` or `anonymous`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, EnumIter, DeriveActiveEnum)]
#[sea_orm(rs_type = "String", db_type = "String(StringLen::None)")]
pub enum OwnerKindDb {
    /// A logged-in account id.
    #[sea_orm(string_value = "user")]
    User,
    /// A browser-kept anonymous id.
    #[sea_orm(string_value = "anonymous")]
    Anonymous,
}

impl From<OwnerKind> for OwnerKindDb {
    fn from(kind: OwnerKind) -> Self {
        match kind {
            OwnerKind::User => Self::User,
            OwnerKind::Anonymous => Self::Anonymous,
        }
    }
}

impl From<OwnerKindDb> for OwnerKind {
    fn from(kind: OwnerKindDb) -> Self {
        match kind {
            OwnerKindDb::User => Self::User,
            OwnerKindDb::Anonymous => Self::Anonymous,
        }
    }
}

/// `rooms.default_join_role` and `room_roles.role`: `owner`, `moderator`, or
/// `guest`. The same three values the domain [`Role`] has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, EnumIter, DeriveActiveEnum)]
#[sea_orm(rs_type = "String", db_type = "String(StringLen::None)")]
pub enum RoleDb {
    /// Full control of the room.
    #[sea_orm(string_value = "owner")]
    Owner,
    /// May mutate playback and the queue.
    #[sea_orm(string_value = "moderator")]
    Moderator,
    /// Read-only participant.
    #[sea_orm(string_value = "guest")]
    Guest,
}

impl From<Role> for RoleDb {
    fn from(role: Role) -> Self {
        match role {
            Role::Owner => Self::Owner,
            Role::Moderator => Self::Moderator,
            Role::Guest => Self::Guest,
        }
    }
}

impl From<RoleDb> for Role {
    fn from(role: RoleDb) -> Self {
        match role {
            RoleDb::Owner => Self::Owner,
            RoleDb::Moderator => Self::Moderator,
            RoleDb::Guest => Self::Guest,
        }
    }
}

/// `accounts.site_role`: `user` or `admin`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, EnumIter, DeriveActiveEnum)]
#[sea_orm(rs_type = "String", db_type = "String(StringLen::None)")]
pub enum SiteRoleDb {
    /// Regular account.
    #[sea_orm(string_value = "user")]
    User,
    /// May use the admin routes.
    #[sea_orm(string_value = "admin")]
    Admin,
}

impl From<SiteRoleDb> for String {
    fn from(role: SiteRoleDb) -> Self {
        role.to_value()
    }
}

impl TryFrom<&str> for SiteRoleDb {
    type Error = DbErr;

    fn try_from(role: &str) -> Result<Self, DbErr> {
        <Self as ActiveEnum>::try_from_value(&role.to_owned())
    }
}

/// `playlist_items.source_kind`: `remote_url` or `local_file`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, EnumIter, DeriveActiveEnum)]
#[sea_orm(rs_type = "String", db_type = "String(StringLen::None)")]
pub enum SourceKindDb {
    /// An item the resolver fetches (URL, YouTube).
    #[sea_orm(string_value = "remote_url")]
    RemoteUrl,
    /// An item served from the local media cache.
    #[sea_orm(string_value = "local_file")]
    LocalFile,
}

impl From<SourceKindDb> for String {
    fn from(kind: SourceKindDb) -> Self {
        kind.to_value()
    }
}

impl TryFrom<&str> for SourceKindDb {
    type Error = DbErr;

    fn try_from(kind: &str) -> Result<Self, DbErr> {
        <Self as ActiveEnum>::try_from_value(&kind.to_owned())
    }
}

/// `playlist_item_sponsor_segments.category`: the SponsorBlock categories the
/// resolver keeps (the same list as
/// [`SPONSOR_CATEGORIES`](bakawatch_schema::room::SPONSOR_CATEGORIES)).
///
/// Unknown upstream categories are dropped at resolve time, before any row is
/// written, so the column only ever holds this set.
#[derive(Clone, Copy, Debug, PartialEq, Eq, EnumIter, DeriveActiveEnum)]
#[sea_orm(rs_type = "String", db_type = "String(StringLen::None)")]
pub enum SponsorCategoryDb {
    /// Paid promotion.
    #[sea_orm(string_value = "sponsor")]
    Sponsor,
    /// Self-promotion.
    #[sea_orm(string_value = "selfpromo")]
    Selfpromo,
    /// Like/subscribe reminder.
    #[sea_orm(string_value = "interaction")]
    Interaction,
    /// Intro animation.
    #[sea_orm(string_value = "intro")]
    Intro,
    /// Outro card.
    #[sea_orm(string_value = "outro")]
    Outro,
    /// Recap/preview.
    #[sea_orm(string_value = "preview")]
    Preview,
    /// Filler tangent.
    #[sea_orm(string_value = "filler")]
    Filler,
    /// Non-music section of a music video.
    #[sea_orm(string_value = "music_offtopic")]
    MusicOfftopic,
}

impl From<SponsorCategoryDb> for String {
    fn from(category: SponsorCategoryDb) -> Self {
        category.to_value()
    }
}

impl TryFrom<&str> for SponsorCategoryDb {
    type Error = DbErr;

    fn try_from(category: &str) -> Result<Self, DbErr> {
        <Self as ActiveEnum>::try_from_value(&category.to_owned())
    }
}

/// `playlist_item_sponsor_segments.action_type`: the resolver keeps only
/// `skip` segments, so the column holds that single value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, EnumIter, DeriveActiveEnum)]
#[sea_orm(rs_type = "String", db_type = "String(StringLen::None)")]
pub enum SponsorActionDb {
    /// The room seeks past the segment.
    #[sea_orm(string_value = "skip")]
    Skip,
}

impl From<SponsorActionDb> for String {
    fn from(action: SponsorActionDb) -> Self {
        action.to_value()
    }
}

impl TryFrom<&str> for SponsorActionDb {
    type Error = DbErr;

    fn try_from(action: &str) -> Result<Self, DbErr> {
        <Self as ActiveEnum>::try_from_value(&action.to_owned())
    }
}
