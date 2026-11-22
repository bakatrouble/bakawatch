//! OIDC identity rows: the `user:identity:{provider}:{sub}` → uid link and
//! the `user:{uid}:identities` SET.
//!
//! The provider label is the constant [`OIDC_PROVIDER`]: the config carries a
//! single IdP (`OIDC_ISSUER`), so one label is unambiguous within a
//! deployment. The identities SET member for an OIDC link is
//! [`OIDC_IDENTITY_MEMBER`]. Email is never read and never used to merge
//! accounts (account-takeover risk): lookup is by `(provider, sub)`
//! only, and a login with no linked user creates a new account.
