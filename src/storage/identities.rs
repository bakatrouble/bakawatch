//! OIDC identity repository: the `(provider, subject)` links behind
//! [`IdentityRepo`].
//!
//! Implemented for [`SqlStore`](crate::storage::sql::SqlStore); the
//! in-process `KevyStore` test backend implements the same trait over
//! the OIDC helpers
//! ([`OidcStore`](bakasync_domain::identities::OidcStore) and
//! [`OidcLinkStore`](bakasync_domain::identities::OidcLinkStore)).

use bakasync_domain::identities::{LinkOutcome, UnlinkOutcome};

/// Durable OIDC identity links: find and link/unlink an identity by
/// `(provider, subject)`, and list the identities linked to a uid. Valkey
/// types never appear in the signatures; the link outcomes are the existing
/// shared enums.
pub trait IdentityRepo: Sync {
    /// Backend error; any error fails the request (no silent fallback).
    /// `Send` because handlers hold the error across awaits, and handler
    /// futures must be `Send`.
    type Error: std::fmt::Debug + Send;

    /// `user:identity:{provider}:{sub}` → uid, or `None` when never linked.
    fn find_identity(
        &self,
        provider: &str,
        sub: &str,
    ) -> impl std::future::Future<Output = Result<Option<String>, Self::Error>> + Send;

    /// Attach `(provider, sub)` to `uid` (`Conflict` when taken by another
    /// uid; idempotent when already attached to `uid`).
    fn link_identity(
        &self,
        provider: &str,
        sub: &str,
        uid: &str,
    ) -> impl std::future::Future<Output = Result<LinkOutcome, Self::Error>> + Send;

    /// Drop the `(provider, *)` identity row pointing at `uid`
    /// (`NoLink` when nothing is linked).
    fn unlink_identity(
        &self,
        provider: &str,
        uid: &str,
    ) -> impl std::future::Future<Output = Result<UnlinkOutcome, Self::Error>> + Send;

    /// Members of `user:{uid}:identities` (login methods); empty when the
    /// row or set is absent.
    fn list_identities(
        &self,
        uid: &str,
    ) -> impl std::future::Future<Output = Result<Vec<String>, Self::Error>> + Send;
}
