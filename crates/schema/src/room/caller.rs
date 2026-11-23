//! Caller identity: who is asking, account or anonymous.
//!
//! Moved out of `bakawatch-ws` (`realtime::room::lifecycle::admission`) so `bakawatch-auth`
//! can resolve sessions to callers without depending on the WS engine.
//! Pure types only: no storage, no sessions, no transport.

use crate::room::OwnerKind;

/// Site role of a logged-in caller.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SiteRole {
    /// Regular logged-in user.
    #[default]
    User,
    /// Site admin (no extra room rights; roles still decide mutations).
    Admin,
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
