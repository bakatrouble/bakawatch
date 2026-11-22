//! Uptrace DSN (`UPTRACE_DSN` / `--uptrace-dsn`): `scheme://token@host[:port][?grpc=port]`.
//!
//! The OTLP/HTTP base URL is `scheme://host[:port]` (no credentials). The full
//! DSN travels in the `uptrace-dsn` header. The token is a write secret, so
//! `Debug` never prints it and parse errors never echo the input.

use std::convert::Infallible;
use std::fmt;
use std::str::FromStr;

/// Header that carries the Uptrace DSN on every OTLP request.
pub const UPTRACE_DSN_HEADER: &str = "uptrace-dsn";

/// A parsed Uptrace DSN.
#[derive(Clone, PartialEq, Eq)]
pub struct UptraceDsn {
    endpoint: String,
    dsn: String,
}

impl UptraceDsn {
    /// OTLP/HTTP base URL without credentials, e.g. `https://api.uptrace.dev`.
    #[must_use]
    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    /// Full DSN, sent as the `uptrace-dsn` header. Secret: never log it.
    #[must_use]
    pub fn dsn(&self) -> &str {
        &self.dsn
    }
}

impl fmt::Debug for UptraceDsn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "UptraceDsn {{ endpoint: {:?}, dsn: \"[REDACTED]\" }}",
            self.endpoint
        )
    }
}

/// The raw `UPTRACE_DSN` value. Clap cannot fail on it and never echoes it
/// in an error; validation reports a bad value without showing it.
#[derive(Clone, PartialEq, Eq)]
pub struct DsnInput(pub String);

impl FromStr for DsnInput {
    type Err = Infallible;

    fn from_str(raw: &str) -> Result<Self, Infallible> {
        Ok(Self(raw.to_owned()))
    }
}

impl fmt::Debug for DsnInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DsnInput([REDACTED])")
    }
}

const FORMAT_HINT: &str =
    "expected https://<token>@<host>[:port][?grpc=port]; unset UPTRACE_DSN to disable Uptrace";

impl FromStr for UptraceDsn {
    type Err = String;

    fn from_str(raw: &str) -> Result<Self, String> {
        let dsn = raw.trim();
        let invalid = || FORMAT_HINT.to_owned();
        let (scheme, rest) = dsn.split_once("://").ok_or_else(invalid)?;
        if scheme != "http" && scheme != "https" {
            return Err(invalid());
        }
        let (token, after) = rest.split_once('@').ok_or_else(invalid)?;
        let authority = after.split(['?', '/']).next().unwrap_or_default();
        let plain = dsn.is_ascii() && !dsn.chars().any(char::is_whitespace);
        if !plain || token.is_empty() || authority.is_empty() {
            return Err(invalid());
        }
        let endpoint = format!("{scheme}://{authority}");
        let uri: http::Uri = endpoint.parse().map_err(|_| invalid())?;
        uri.authority().ok_or_else(invalid)?;
        Ok(Self {
            endpoint,
            dsn: dsn.to_owned(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cloud_dsn_yields_https_endpoint() {
        let dsn: UptraceDsn = "https://tok123@api.uptrace.dev?grpc=4317".parse().unwrap();
        assert_eq!(dsn.endpoint(), "https://api.uptrace.dev");
        assert_eq!(dsn.dsn(), "https://tok123@api.uptrace.dev?grpc=4317");
    }

    #[test]
    fn self_hosted_dsn_keeps_port() {
        let dsn: UptraceDsn = " http://p1@localhost:14318?grpc=14317 ".parse().unwrap();
        assert_eq!(dsn.endpoint(), "http://localhost:14318");
        assert_eq!(dsn.dsn(), "http://p1@localhost:14318?grpc=14317");
    }

    #[test]
    fn malformed_dsns_are_rejected() {
        for raw in [
            "api.uptrace.dev",
            "ftp://tok@host",
            "https://@host",
            "https://tok@",
            "https://tok@ho st",
            "https://tok@hôst",
        ] {
            assert!(raw.parse::<UptraceDsn>().is_err(), "{raw}");
        }
    }

    #[test]
    fn raw_input_is_redacted_in_debug() {
        let raw: DsnInput = "https://supersecret@api.uptrace.dev".parse().unwrap();
        assert!(!format!("{raw:?}").contains("supersecret"));
    }

    #[test]
    fn debug_and_errors_never_show_the_token() {
        let dsn: UptraceDsn = "https://supersecret@api.uptrace.dev".parse().unwrap();
        assert!(!format!("{dsn:?}").contains("supersecret"));
        let err = "ftp://supersecret@host".parse::<UptraceDsn>().unwrap_err();
        assert!(!err.contains("supersecret"), "{err}");
    }
}
