//! Session cookie layer and the Valkey session store.
//!
//! The HTTP session mechanism: the `bakawatch_session` cookie plus the
//! [`store::ValkeySessionStore`] backing it. Auth procedures (login rules,
//! OIDC flows, caller resolution) live in `bakawatch-auth`; this module
//! holds only the HTTP/session wiring.

pub mod accounts;
pub mod layer;

#[cfg(test)]
mod tests;
