//! Account view: the row shape the store hands to the crates above it.
//!
//! The store keeps its own row struct (`StoredAccount`) inside
//! `bakawatch-store`; callers outside it receive [`AccountView`], which
//! carries everything the auth decisions need and never the password hash.

use serde::{Deserialize, Serialize};

use crate::room::caller::SiteRole;

/// Whether a local password or a linked OIDC identity can log the account in.
/// @openapi
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LoginMethod {
    /// A local password is set.
    Local,
    /// An OIDC identity is linked.
    Oidc,
}

/// One account as the store exposes it outside its own crate.
///
/// `has_password` replaces the stored PHC string: callers only ever ask
/// "is a local password set?", and the hash itself stays in the store
/// (fetched through `AccountsRepo::password_hash` at the verify step).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountView {
    /// Random id; the `user:{uid}` key suffix.
    pub uid: String,
    /// Username as originally registered (case preserved for display).
    pub username: String,
    /// Optional display name (null when unset).
    pub display_name: Option<String>,
    /// Site role: `user` or `admin`.
    pub site_role: SiteRole,
    /// Disabled accounts cannot log in.
    pub disabled: bool,
    /// Whether a local password hash is set (false for OIDC-only users).
    pub has_password: bool,
    /// When the account was created.
    pub created_at: time::OffsetDateTime,
}
