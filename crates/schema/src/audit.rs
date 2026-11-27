//! The admin audit vocabulary: the actions the audit log records.
//!
//! The stored text (`audits.action`) is the dotted name of each variant. The
//! enum is closed: the log holds only what the code records, and a row with
//! another action does not decode.

use serde::Serialize;

#[cfg(feature = "sea-orm")]
use sea_orm::{DeriveActiveEnum, EnumIter};

/// Declares [`AuditAction`] from one table: each variant and its dotted wire
/// name. The serde rename and the SeaORM string value both come from the
/// name, so the two cannot drift apart.
macro_rules! audit_actions {
    ($( $(#[$doc:meta])* $variant:ident = $wire:literal, )*) => {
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
            $(
                $(#[$doc])*
                #[serde(rename = $wire)]
                #[cfg_attr(feature = "sea-orm", sea_orm(string_value = $wire))]
                $variant,
            )*
        }
    };
}

audit_actions! {
    /// The `admin create` command made a new account an admin.
    Create = "admin.create",
    /// The `admin create` command promoted an existing account.
    Promote = "admin.promote",
    /// An admin changed an account's site role.
    SetRole = "admin.set_role",
    /// An admin disabled an account.
    Disable = "admin.disable",
    /// An admin re-enabled an account.
    Enable = "admin.enable",
    /// An admin deleted a room they do not own.
    RoomDelete = "room.delete",
}

crate::variant_name::variant_str!(AuditAction);
