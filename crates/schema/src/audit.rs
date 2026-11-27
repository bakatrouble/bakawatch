//! The admin audit vocabulary: the actions the audit log records.
//!
//! The stored text (`audits.action`) is the dotted name of each variant. The
//! enum is closed: the log holds only what the code records, and a row with
//! another action does not decode.

#[cfg(feature = "sea-orm")]
use sea_orm::{DeriveActiveEnum, EnumIter};

/// One admin action in the audit log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "sea-orm", derive(EnumIter, DeriveActiveEnum))]
#[cfg_attr(
    feature = "sea-orm",
    sea_orm(
        rs_type = "String",
        db_type = "String(sea_orm::sea_query::StringLen::None)"
    )
)]
pub enum AuditAction {
    /// The `admin create` command made a new account an admin.
    #[cfg_attr(feature = "sea-orm", sea_orm(string_value = "admin.create"))]
    Create,
    /// The `admin create` command promoted an existing account.
    #[cfg_attr(feature = "sea-orm", sea_orm(string_value = "admin.promote"))]
    Promote,
    /// An admin changed an account's site role.
    #[cfg_attr(feature = "sea-orm", sea_orm(string_value = "admin.set_role"))]
    SetRole,
    /// An admin disabled an account.
    #[cfg_attr(feature = "sea-orm", sea_orm(string_value = "admin.disable"))]
    Disable,
    /// An admin re-enabled an account.
    #[cfg_attr(feature = "sea-orm", sea_orm(string_value = "admin.enable"))]
    Enable,
    /// An admin deleted a room they do not own.
    #[cfg_attr(feature = "sea-orm", sea_orm(string_value = "room.delete"))]
    RoomDelete,
}

impl AuditAction {
    /// The dotted name the log stores and the logs print.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Create => "admin.create",
            Self::Promote => "admin.promote",
            Self::SetRole => "admin.set_role",
            Self::Disable => "admin.disable",
            Self::Enable => "admin.enable",
            Self::RoomDelete => "room.delete",
        }
    }
}
