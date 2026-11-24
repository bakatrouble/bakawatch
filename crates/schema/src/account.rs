//! Account view: the row shape the store hands to the crates above it.
//!
//! The store keeps its own row struct (`StoredAccount`) inside
//! `bakawatch-store`; callers outside it receive [`AccountView`], which
//! carries everything the auth decisions need and never the password hash.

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
    pub site_role: String,
    /// Disabled accounts cannot log in.
    pub disabled: bool,
    /// Whether a local password hash is set (false for OIDC-only users).
    pub has_password: bool,
    /// Unix seconds at creation, stored as a string.
    pub created_at: String,
}
