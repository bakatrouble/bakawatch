//! Caller identity: who is asking, account or anonymous.
//!
//! Moved out of `bakawatch-ws` (`realtime::room::lifecycle::admission`) so `bakawatch-auth`
//! can resolve sessions to callers without depending on the WS engine.
//! Pure types only: no storage, no sessions, no transport.

use serde::{Deserialize, Serialize};

use crate::account::AccountView;
use crate::room::OwnerKind;

#[cfg(feature = "sea-orm")]
use sea_orm::{DeriveActiveEnum, EnumIter};

/// Site role of a logged-in caller. Stored as `user` or `admin` in
/// `accounts.site_role`, and carried in the same lowercase text on the wire.
/// @openapi
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "sea-orm", derive(EnumIter, DeriveActiveEnum))]
#[cfg_attr(
    feature = "sea-orm",
    sea_orm(
        rs_type = "String",
        rename_all = "camelCase",
        db_type = "String(sea_orm::sea_query::StringLen::None)"
    )
)]
pub enum SiteRole {
    /// Regular logged-in user.
    #[default]
    User,
    /// Site admin (no extra room rights; roles still decide mutations).
    Admin,
}

crate::variant_name::variant_str!(SiteRole);

impl Caller {
    /// `true` for a site-admin account caller (never anonymous).
    #[must_use]
    pub fn is_site_admin(&self) -> bool {
        matches!(
            self,
            Self::Account {
                site_role: SiteRole::Admin,
                ..
            }
        )
    }
}

/// Who is asking: a browser-kept anonymous `userId + userSecret` pair
/// or a logged-in account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Caller {
    /// Anonymous identity; owns created rooms as [`OwnerKind::Anonymous`].
    Anonymous {
        /// Browser-kept user id (also the future owner id).
        user_id: String,
        /// Browser-kept secret (stored only as a hash by identity keys;
        /// carried here so callers thread one value through).
        user_secret: String,
    },
    /// Logged-in account (local or OIDC); owns rooms as [`OwnerKind::User`].
    Account {
        /// Account user id (also the future owner id).
        user_id: String,
        /// Site role from the account session.
        site_role: SiteRole,
    },
}

impl Caller {
    /// Id that becomes `owner_id` (and `creator.id`) of a created room.
    #[must_use]
    pub fn user_id(&self) -> &str {
        match self {
            Self::Anonymous { user_id, .. } | Self::Account { user_id, .. } => user_id,
        }
    }

    /// Owner kind a created room records for this caller.
    #[must_use]
    pub fn owner_kind(&self) -> OwnerKind {
        match self {
            Self::Anonymous { .. } => OwnerKind::Anonymous,
            Self::Account { .. } => OwnerKind::User,
        }
    }
}

impl From<&AccountView> for Caller {
    fn from(account: &AccountView) -> Self {
        Self::Account {
            user_id: account.uid.clone(),
            site_role: account.site_role,
        }
    }
}
