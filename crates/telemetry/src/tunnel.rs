//! The browser tunnel's target: the one project the page may report to.
//!
//! Browsers behind a content blocker cannot reach the Sentry server itself, so
//! the page posts its envelopes to the app and the app forwards them. The
//! target accepts only envelopes addressed (by their `dsn` header) to the
//! configured browser DSN, so the route is no open relay.

use sentry::types::Dsn;

/// The configured browser project.
#[derive(Debug, Clone)]
pub struct TunnelTarget {
    dsn: Dsn,
}

impl TunnelTarget {
    /// The target for `dsn`; `None` when it is not a DSN.
    #[must_use]
    pub fn new(dsn: &str) -> Option<Self> {
        dsn.parse().ok().map(|dsn| Self { dsn })
    }

    /// Whether the envelope's header names this project's DSN. The header is
    /// the envelope's first line, a JSON object.
    #[must_use]
    pub fn accepts(&self, envelope: &[u8]) -> bool {
        let line = envelope
            .split(|byte| *byte == b'\n')
            .next()
            .unwrap_or_default();
        let Ok(header) = serde_json::from_slice::<serde_json::Value>(line) else {
            return false;
        };
        header
            .get("dsn")
            .and_then(serde_json::Value::as_str)
            .and_then(|dsn| dsn.parse::<Dsn>().ok())
            .is_some_and(|dsn| dsn == self.dsn)
    }

    /// The project's envelope endpoint.
    #[must_use]
    pub fn url(&self) -> String {
        self.dsn.envelope_api_url().to_string()
    }

    /// The `X-Sentry-Auth` value the server authenticates the project by.
    #[must_use]
    pub fn auth(&self) -> String {
        format!(
            "Sentry sentry_version=7, sentry_key={}",
            self.dsn.public_key()
        )
    }
}
