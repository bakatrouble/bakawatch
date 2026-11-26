//! Room creation admission rules.
//!
//! Pure decision logic ([`decide`]) plus the thin Store-backed entry point
//! ([`create_room`]) that runs the decision, claims the slug through the slug
//! module ([`crate::room::lifecycle::slugs`]), stores the owner identity, and
//! registers the room in the SQL registry. Creation is a REST action
//! (`POST /api/rooms`); `room:join` only joins an existing room.
//!
//! Matrix: anonymous callers create only with a server-generated random slug
//! and only while `ALLOW_ANONYMOUS=true`; any custom slug from an anonymous
//! caller is rejected with `custom_slug_requires_login`. Logged-in callers
//! may create with a random or a custom slug. `slug_taken` surfaces only from
//! the existence check or the atomic claim race, never from [`decide`].

pub mod create;

pub use create::{AdmissionError, create_room, finish_claim};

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

/// Why a room creation was refused. [`RejectReason::reason`] is the wire code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RejectReason {
    /// Anonymous creation while `ALLOW_ANONYMOUS=false`.
    CreateForbidden,
    /// Custom slug with bad format or a reserved name.
    SlugInvalid,
    /// The slug is already claimed (existence check or lost claim race).
    SlugTaken,
    /// Anonymous caller asked for a custom slug while creation is allowed.
    CustomSlugRequiresLogin,
}

impl RejectReason {
    /// Wire code for the refusal.
    #[must_use]
    pub fn reason(&self) -> &'static str {
        match self {
            Self::CreateForbidden => "create_forbidden",
            Self::SlugInvalid => "slug_invalid",
            Self::SlugTaken => "slug_taken",
            Self::CustomSlugRequiresLogin => "custom_slug_requires_login",
        }
    }
}

impl std::fmt::Display for RejectReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.reason())
    }
}

/// The anonymous [`Caller`] for a browser-kept `userId` + `userSecret` pair.
/// `None` unless both members are present and non-empty.
#[must_use]
pub fn anonymous_caller(user_id: Option<&str>, user_secret: Option<&str>) -> Option<Caller> {
    match (user_id, user_secret) {
        (Some(id), Some(secret)) if !id.trim().is_empty() && !secret.is_empty() => {
            Some(Caller::Anonymous {
                user_id: id.to_owned(),
                user_secret: secret.to_owned(),
            })
        }
        _ => None,
    }
}

/// Pure creation decision.
///
/// `requested_slug` is the requested room id (`None` when the client did not
/// pick one); blank input counts as absent. Only `config.allow_anonymous` is
/// read — env is never re-read here.
///
/// # Errors
///
/// The [`RejectReason`] that refuses the creation.
pub fn decide(
    caller: &Caller,
    requested_slug: Option<&str>,
    config: &WsConfig,
) -> Result<SlugMode, RejectReason> {
    let requested = requested_slug.map(str::trim).filter(|s| !s.is_empty());
    match caller {
        Caller::Anonymous { .. } if !config.allow_anonymous => Err(RejectReason::CreateForbidden),
        Caller::Anonymous { .. } if requested.is_some() => {
            Err(RejectReason::CustomSlugRequiresLogin)
        }
        Caller::Anonymous { .. } => Ok(SlugMode::Random),
        Caller::Account { .. } => match requested {
            None => Ok(SlugMode::Random),
            Some(raw) => slugs::normalize_custom_slug(raw)
                .map(SlugMode::Custom)
                .map_err(|_| RejectReason::SlugInvalid),
        },
    }
}
