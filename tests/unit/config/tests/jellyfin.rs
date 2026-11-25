//! Jellyfin settings through the layers (SYNC-245): the TOML list, the
//! single-server env form, startup validation, and key redaction.

use super::{VALKEY_URL, serve_all, serve_env, write};
use bakawatch::config::{ConfigError, FileLayers};

const KEY: &str = "jf-KEY-0123456789";

#[test]
fn toml_list_and_single_env_server_join_and_feed_the_allowlist() {
    let dir = tempfile::tempdir().unwrap();
    let toml = dir.path().join("bakawatch.toml");
    write(
        &toml,
        &format!(
            "[[media.jellyfin]]\nbase_url = \"https://jf.home.example/\"\napi_key = \"{KEY}\"\n"
        ),
    );
    let cfg = serve_all(
        &[],
        &[
            ("STORE__VALKEY_URL", VALKEY_URL),
            ("MEDIA__JELLYFIN_BASE_URL", "https://jf2.home.example"),
            ("MEDIA__JELLYFIN_API_KEY", "123456"),
        ],
        &FileLayers {
            config: Some(toml),
            env_file: None,
        },
    )
    .unwrap();
    let servers = cfg.media.jellyfin_servers().unwrap();
    let bases: Vec<&str> = servers.iter().map(|s| s.base_url.as_str()).collect();
    assert_eq!(
        bases,
        ["https://jf.home.example", "https://jf2.home.example"]
    );
    // A numeric-looking key stays a string (explicit kind in the loader).
    assert_eq!(servers[1].api_key.expose(), "123456");
    let hosts = cfg.media.proxy_allow_private_hosts_normalized();
    assert!(hosts.contains(&"jf.home.example".to_owned()), "{hosts:?}");
    assert!(hosts.contains(&"jf2.home.example".to_owned()), "{hosts:?}");
    cfg.validate().unwrap();
}

#[test]
fn startup_refuses_a_malformed_jellyfin_server_without_echoing_the_key() {
    let cfg = serve_env(
        &[],
        &[
            ("STORE__VALKEY_URL", VALKEY_URL),
            ("MEDIA__JELLYFIN_BASE_URL", "ftp://jf.example"),
            ("MEDIA__JELLYFIN_API_KEY", KEY),
        ],
    )
    .unwrap();
    let err = cfg.validate().expect_err("bad scheme must stop startup");
    let text = err.to_string();
    assert!(text.contains("MEDIA__JELLYFIN"), "{text}");
    assert!(!text.contains(KEY), "key echoed: {text}");
    assert!(matches!(err, ConfigError::Invalid { .. }));
}

#[test]
fn a_lone_jellyfin_half_is_refused() {
    let cfg = serve_env(
        &[],
        &[
            ("STORE__VALKEY_URL", VALKEY_URL),
            ("MEDIA__JELLYFIN_API_KEY", KEY),
        ],
    )
    .unwrap();
    assert!(cfg.validate().is_err());
}

#[test]
fn key_and_list_stay_out_of_the_summary_and_the_report() {
    let dir = tempfile::tempdir().unwrap();
    let toml = dir.path().join("bakawatch.toml");
    write(
        &toml,
        &format!("[[media.jellyfin]]\nbase_url = \"https://jf.example\"\napi_key = \"{KEY}\"\n"),
    );
    let files = FileLayers {
        config: Some(toml),
        env_file: None,
    };
    let flags = super::parse(&[]).serve;
    let loaded = bakawatch::config::load_with(
        &flags,
        &files,
        vec![
            ("STORE__VALKEY_URL".to_owned(), VALKEY_URL.to_owned()),
            ("MEDIA__JELLYFIN_API_KEY".to_owned(), KEY.to_owned()),
            (
                "MEDIA__JELLYFIN_BASE_URL".to_owned(),
                "https://jf2.example".to_owned(),
            ),
        ],
    )
    .unwrap();
    assert!(!loaded.report.contains(KEY), "{}", loaded.report);
    assert!(!loaded.config.summary().contains(KEY));
    assert!(!format!("{:?}", loaded.config.media).contains(KEY));
    assert!(loaded.config.summary().contains("jellyfin_servers=2"));
}
