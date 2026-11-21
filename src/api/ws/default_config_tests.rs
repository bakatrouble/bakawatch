//! Pin [`super::default_serve_config`] to clap: the test default is a
//! literal (see the function docs), so this test parses the same fixed argv
//! and fails if any field drifts from its clap defaults.

use super::*;

/// Egress-proxy fields are runner-env-driven (`HTTP_PROXY` and friends are
/// commonly set where tests run; see the NOTE in `config/tests.rs`), so the
/// expected value mirrors the ambient environment instead of asserting
/// `None`. A changed clap *default* still fails this test in any
/// environment without that variable set.
fn with_runner_proxy_env(mut cfg: crate::config::ServeConfig) -> crate::config::ServeConfig {
    cfg.http_proxy = std::env::var("HTTP_PROXY").ok();
    cfg.https_proxy = std::env::var("HTTPS_PROXY").ok();
    cfg.no_proxy = std::env::var("NO_PROXY").ok();
    cfg
}

#[test]
fn default_serve_config_matches_clap() {
    use clap::Parser as _;
    let parsed =
        crate::config::Cli::try_parse_from(["bakasync", "--valkey-url", "redis://127.0.0.1:6379"])
            .unwrap()
            .serve;
    assert_eq!(
        format!("{:?}", with_runner_proxy_env(default_serve_config())),
        format!("{:?}", parsed),
        "literal test default drifted from clap defaults"
    );
}
