//! Session cookie layer and the Valkey session store.
//!
//! The HTTP session mechanism: the `bakasync_session` cookie plus the
//! [`store::ValkeySessionStore`] backing it. Auth procedures (login rules,
//! OIDC flows, caller resolution) live in `bakasync-auth`; this module
//! holds only the HTTP/session wiring.

pub mod layer;
pub mod store;

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
