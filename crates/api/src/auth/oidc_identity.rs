//! OIDC identity rows: the `user:identity:{provider}:{sub}` → uid link and
//! the `user:{uid}:identities` SET (`PLAN.md` §4, §2.8).
//!
//! Moved to [`bakasync_domain::identities`] (SYNC-203 step 2); this module
//! re-exports the constants, claim types, and [`OidcStore`] trait so
//! existing `crate::auth::oidc_identity::*` paths keep working. The Valkey
//! `impl` for [`Store`](bakasync_store::valkey::Store) lives in the
//! `bakasync-store` crate (SYNC-205 step 4).
//!
//! The provider label is the constant [`OIDC_PROVIDER`]: the config carries a
//! single IdP (`OIDC_ISSUER`), so one label is unambiguous within a
//! deployment. The identities SET member for an OIDC link is
//! [`OIDC_IDENTITY_MEMBER`]. Email is never read and never used to merge
//! accounts (account-takeover risk, §2.8): lookup is by `(provider, sub)`
//! only, and a login with no linked user creates a new account.

pub use bakasync_domain::identities::{
    ClaimOidcOutcome, NewOidcAccount, OIDC_IDENTITY_MEMBER, OIDC_PROVIDER, OidcStore,
};
pub use bakasync_store::identities::CLAIM_OIDC_SCRIPT;
