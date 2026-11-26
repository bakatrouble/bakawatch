//! `API__TRUSTED_PROXIES` / `--trusted-proxies` (SYNC-296): the default trusts
//! no proxy, both layers parse a list, and a malformed entry fails validation.

use super::{VALKEY_URL, serve_cfg, serve_env};
use bakawatch::config::ConfigError;

#[test]
fn trusted_proxies_default_to_none() {
    let cfg = serve_cfg(&["--valkey-url", VALKEY_URL]);
    assert!(cfg.api.trusted_proxies.is_empty());
    assert!(cfg.api.client_ip().is_ok());
}

#[test]
fn trusted_proxies_flag_splits_on_commas() {
    let cfg = serve_cfg(&[
        "--valkey-url",
        VALKEY_URL,
        "--trusted-proxies",
        "10.0.0.0/8,172.18.0.5",
    ]);
    assert_eq!(cfg.api.trusted_proxies, ["10.0.0.0/8", "172.18.0.5"]);
    assert!(cfg.validate().is_ok());
}

#[test]
fn trusted_proxies_env_is_a_list() {
    let cfg = serve_env(
        &[],
        &[
            ("STORE__VALKEY_URL", VALKEY_URL),
            ("API__TRUSTED_PROXIES", "10.0.0.0/8,172.18.0.0/16"),
        ],
    )
    .unwrap();
    assert_eq!(cfg.api.trusted_proxies, ["10.0.0.0/8", "172.18.0.0/16"]);
    assert!(cfg.validate().is_ok());
}

#[test]
fn malformed_trusted_proxy_fails_validate() {
    let cfg = serve_cfg(&[
        "--valkey-url",
        VALKEY_URL,
        "--trusted-proxies",
        "10.0.0.0/33",
    ]);
    assert!(matches!(
        cfg.validate(),
        Err(ConfigError::Invalid {
            key: "API__TRUSTED_PROXIES",
            ..
        })
    ));
}
