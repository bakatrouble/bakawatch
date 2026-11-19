//! OIDC identity repository: the `user:identity:{provider}:{sub}` links
//! behind [`IdentityRepo`].
//!
//! The Valkey implementation wraps the existing OIDC helpers
//! ([`OidcStore`](crate::auth::oidc_identity::OidcStore) and
//! [`OidcLinkStore`](crate::auth::oidc_link::OidcLinkStore)). No Lua script
//! is moved or rewritten here.

use crate::auth::oidc_identity::OidcStore;
use crate::auth::oidc_link::{LinkOutcome, OidcLinkStore, UnlinkOutcome};
use crate::storage::valkey::Store;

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

impl IdentityRepo for Store {
    type Error = crate::storage::valkey::StoreError;

    async fn find_identity(
        &self,
        provider: &str,
        sub: &str,
    ) -> Result<Option<String>, Self::Error> {
        OidcStore::lookup_identity(self, provider, sub).await
    }

    async fn link_identity(
        &self,
        provider: &str,
        sub: &str,
        uid: &str,
    ) -> Result<LinkOutcome, Self::Error> {
        OidcLinkStore::link_identity(self, provider, sub, uid).await
    }

    async fn unlink_identity(
        &self,
        provider: &str,
        uid: &str,
    ) -> Result<UnlinkOutcome, Self::Error> {
        OidcLinkStore::unlink_identity(self, provider, uid).await
    }

    async fn list_identities(&self, uid: &str) -> Result<Vec<String>, Self::Error> {
        OidcStore::load_identities(self, uid).await
    }
}
