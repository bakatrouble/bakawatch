//! Egress boundary: the SSRF guard and the in-process HTTP CONNECT proxy.
//!
//! [`guard`] holds the pure parsing, allowlist, IP classification, and
//! trait-gated DNS checks; [`dns`] holds the production resolver. [`target`]
//! applies the guard to a CONNECT target and returns the checked addresses
//! the proxy pins its connection to.
//!
//! [`config`] holds the settings the binary fills from the media args, and
//! [`proxy`] is the CONNECT proxy itself. [`endpoint`] records the one egress
//! address of this process so every reqwest client in the media layer can be
//! built with an explicit proxy to it.

pub mod config;
pub mod dns;
pub mod endpoint;
pub mod guard;
pub mod proxy;
pub mod target;

#[cfg(test)]
mod tests;
