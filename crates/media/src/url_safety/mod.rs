//! SSRF guard: `assertPublicHttpUrl` + DNS re-resolve.
//!
//! [`guard`] holds the pure parsing, allowlist, IP classification, and
//! trait-gated DNS checks, with no I/O of their own. [`dns`] holds the
//! production resolver, which does I/O.

pub mod dns;
pub mod guard;

#[cfg(test)]
mod tests;
