//! Room create/join admission rules.
//!
//! Pure decision logic ([`decide`]) plus the thin Store-backed entry point
//! ([`create`] → [`create_room`]) that runs the decision and then claims the
//! slug through the T04 slug module ([`crate::room::lifecycle::slugs`]). No slug logic is
//! duplicated here.
//!
//! Matrix: an existing room is always [`Admission::Join`], for
//! anonymous and account callers alike — joining never requires login. A
//! missing room is a creation request (`room:join` with a new id creates):
//! anonymous callers create only with a server-generated random slug
//! and only while `ALLOW_ANONYMOUS=true`; any custom slug from an anonymous
//! caller is rejected with `custom_slug_requires_login` (a `slug_invalid`
//! style reject with its own wire reason). Logged-in callers may
//! create with a random or a custom slug. `slug_taken` surfaces only from the
//! atomic claim race, never from [`decide`].

pub mod create;
#[cfg(test)]
mod tests;

pub use create::{AdmissionError, RoomCreated, create_room};

use crate::config::WsConfig;
use crate::room::lifecycle::slugs;
use bakawatch_schema::room::caller::Caller;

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
    /// The room exists: join it (always allowed).
    Join,
    /// The room is missing and creation is allowed: create it this way.
    Create {
        /// Random or validated-custom slug mode.
        slug_mode: SlugMode,
    },
    /// Creation refused; send [`RejectReason::reason`] as `room:join:rejected`.
    Reject(RejectReason),
}

/// `room:join:rejected` reasons.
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

/// Pure admission decision.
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
    config: &WsConfig,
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
