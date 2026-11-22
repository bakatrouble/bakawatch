//! Authentication: local accounts, OIDC, sessions.
//!
//! The HTTP handlers live in [`crate::routes::rest`], with their wire DTOs
//! in [`crate::routes::rest::schema`]; this module holds the domain: stores,
//! session handling, OIDC flows, and the traits the storage layer
//! implements.

pub mod accounts;
pub mod caller;
pub mod local;
pub mod oidc;
pub mod oidc_flow;
pub mod oidc_identity;
pub mod oidc_link;
pub mod oidc_provider;
pub mod sessions;
