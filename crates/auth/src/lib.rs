//! Authentication procedures: account rules, local password checks,
//! OIDC config and flow, provider handling, identity link helpers, session
//! rules, and caller resolution.
//!
//! No HTTP handlers, no axum routing, no cookies, no session store: the
//! HTTP layer lives in `bakawatch-api` and calls into here. The session
//! cookie layer and [`ValkeySessionStore`](https://docs.rs/tower-sessions)
//! stay in `bakawatch-api` (`session` module).

pub mod account;
pub mod accounts;
pub mod admin;
pub mod caller;
pub mod config;
pub mod local;
pub mod local_async;
pub mod local_flow;
pub mod oidc;
pub mod oidc_complete;
pub mod oidc_flow;
pub mod oidc_link;
pub mod oidc_provider;
pub mod session_accounts;
pub mod session_store;
pub mod sessions;
pub mod throttle;
// Behind `test-helpers` only (not `cfg(test)`): the FakeIdp OIDC test server
// needs the optional axum/base64/hmac/sha2 deps, which the feature enables.
// Never enabled in production builds.
#[cfg(feature = "test-helpers")]
pub mod test_helpers;
