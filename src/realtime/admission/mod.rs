//! Room create/join admission rules (`PLAN.md` §2.8, §2.4, §2.3, §5).
//!
//! Pure decision logic ([`decide`]) plus the thin Store-backed entry point
//! ([`create`] → [`create_room`]) that runs the decision and then claims the
//! slug through the T04 slug module ([`super::slugs`]). No slug logic is
//! duplicated here.
//!
//! Matrix (§2.8): an existing room is always [`Admission::Join`], for
//! anonymous and account callers alike — joining never requires login. A
//! missing room is a creation request (`room:join` with a new id creates,
//! §2.3): anonymous callers create only with a server-generated random slug
//! and only while `ALLOW_ANONYMOUS=true`; any custom slug from an anonymous
//! caller is rejected with `custom_slug_requires_login` (a `slug_invalid`
//! style reject, new wire reason documented in §2.8). Logged-in callers may
//! create with a random or a custom slug. `slug_taken` surfaces only from the
//! atomic claim race, never from [`decide`].

pub mod create;
#[cfg(test)]
mod tests;

pub use create::{AdmissionError, RoomCreated, create_room};

use super::slugs;
use super::state::OwnerKind;
use crate::config::ServeConfig;

/// Site role of a logged-in caller. Defined here so admission stays
/// independent of how the account session (A04) is read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SiteRole {
    /// Regular logged-in user.
    #[default]
    User,
    /// Site admin (no extra room rights; roles still decide mutations).
    Admin,
}

/// Who is asking: a browser-kept anonymous `userId + userSecret` pair (§5)
/// or a logged-in account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Caller {
    /// Anonymous identity; owns created rooms as [`OwnerKind::Anonymous`].
    Anonymous {
        /// Browser-kept user id (also the future owner id).
        user_id: String,
        /// Browser-kept secret (stored only as a hash by T05 identity keys;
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

    /// Owner kind a created room records for this caller (§2.4).
    #[must_use]
    pub fn owner_kind(&self) -> OwnerKind {
        match self {
            Self::Anonymous { .. } => OwnerKind::Anonymous,
            Self::Account { .. } => OwnerKind::User,
        }
    }
}

/// How a new room gets its slug.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SlugMode {
    /// Server-generated `petname` slug, collision-retried by `slugs.rs`.
    Random,
    /// Caller-chosen slug, already trimmed + lowercased + validated.
    Custom(String),
}

/// Pure admission outcome for a `room:join` targeting `requested_slug`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Admission {
    /// The room exists: join it (always allowed, §2.8).
    Join,
    /// The room is missing and creation is allowed: create it this way.
    Create {
        /// Random or validated-custom slug mode.
        slug_mode: SlugMode,
    },
    /// Creation refused; send [`RejectReason::reason`] as `room:join:rejected`.
    Reject(RejectReason),
}

/// `room:join:rejected` reasons (§2.3 plus the §2.8 addition).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RejectReason {
    /// Anonymous creation while `ALLOW_ANONYMOUS=false`.
    CreateForbidden,
    /// Custom slug with bad format or a reserved name.
    SlugInvalid,
    /// Lost the atomic claim race (from [`create_room`], never [`decide`]).
    SlugTaken,
    /// Anonymous caller asked for a custom slug while creation is allowed.
    CustomSlugRequiresLogin,
    /// Catch-all for join paths that cannot create and have no room to join.
    Unknown,
}

impl RejectReason {
    /// Wire code for `room:join:rejected`.
    #[must_use]
    pub fn reason(&self) -> &'static str {
        match self {
            Self::CreateForbidden => "create_forbidden",
            Self::SlugInvalid => "slug_invalid",
            Self::SlugTaken => "slug_taken",
            Self::CustomSlugRequiresLogin => "custom_slug_requires_login",
            Self::Unknown => "unknown",
        }
    }
}

impl std::fmt::Display for RejectReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.reason())
    }
}

/// Pure admission decision (§2.8).
///
/// `requested_slug` is the target room id (`None` when the client did not
/// pick one); blank input counts as absent. `room_exists` is whether the room
/// is already claimed. Only `config.allow_anonymous` is read — env is never
/// re-read here.
#[must_use]
pub fn decide(
    caller: &Caller,
    requested_slug: Option<&str>,
    room_exists: bool,
    config: &ServeConfig,
) -> Admission {
    if room_exists {
        return Admission::Join;
    }
    let requested = requested_slug.map(str::trim).filter(|s| !s.is_empty());
    match caller {
        Caller::Anonymous { .. } if !config.allow_anonymous => {
            Admission::Reject(RejectReason::CreateForbidden)
        }
        Caller::Anonymous { .. } if requested.is_some() => {
            Admission::Reject(RejectReason::CustomSlugRequiresLogin)
        }
        Caller::Anonymous { .. } => Admission::Create {
            slug_mode: SlugMode::Random,
        },
        Caller::Account { .. } => match requested {
            None => Admission::Create {
                slug_mode: SlugMode::Random,
            },
            Some(raw) => match slugs::normalize_custom_slug(raw) {
                Ok(slug) => Admission::Create {
                    slug_mode: SlugMode::Custom(slug),
                },
                Err(_) => Admission::Reject(RejectReason::SlugInvalid),
            },
        },
    }
}
