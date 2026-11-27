//! The admin audit vocabulary: the actions the audit log records.
//!
//! The stored text (`audits.action`) is the dotted name of each variant. The
//! enum is closed: the log holds only what the code records, and a row with
//! another action does not decode.

use serde::Serialize;

#[cfg(feature = "sea-orm")]
use sea_orm::{DeriveActiveEnum, EnumIter};

/// One admin action in the audit log.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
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
    #[serde(rename = "admin.create")]
    #[cfg_attr(feature = "sea-orm", sea_orm(string_value = "admin.create"))]
    Create,
    /// The `admin create` command promoted an existing account.
    #[serde(rename = "admin.promote")]
    #[cfg_attr(feature = "sea-orm", sea_orm(string_value = "admin.promote"))]
    Promote,
    /// An admin changed an account's site role.
    #[serde(rename = "admin.set_role")]
    #[cfg_attr(feature = "sea-orm", sea_orm(string_value = "admin.set_role"))]
    SetRole,
    /// An admin disabled an account.
    #[serde(rename = "admin.disable")]
    #[cfg_attr(feature = "sea-orm", sea_orm(string_value = "admin.disable"))]
    Disable,
    /// An admin re-enabled an account.
    #[serde(rename = "admin.enable")]
    #[cfg_attr(feature = "sea-orm", sea_orm(string_value = "admin.enable"))]
    Enable,
    /// An admin deleted a room they do not own.
    #[serde(rename = "room.delete")]
    #[cfg_attr(feature = "sea-orm", sea_orm(string_value = "room.delete"))]
    RoomDelete,
}

crate::variant_name::variant_str!(AuditAction);
