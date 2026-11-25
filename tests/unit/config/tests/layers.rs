//! Layer tests: the environment, the `.env` file and the TOML file, in
//! precedence order, plus the source report.
//!
//! Driven through [`load_with`], so the process environment is never touched
//! and the file layers point at temporary files.

use std::path::Path;

use super::{VALKEY_URL, serve_all, serve_env, write};
use bakawatch::config::{ConfigError, FileLayers, default_config_file};

#[test]
fn nested_env_names_fill_the_sections_and_defaults_fill_the_rest() {
    let cfg = serve_env(
        &[],
        &[
            ("STORE__VALKEY_URL", VALKEY_URL),
            ("STORE__VALKEY_OP_TIMEOUT_MS", "2000"),
            ("STORE__DATABASE_URL", "postgres://db:5432/app"),
            ("MEDIA__YTDLP_BIN", "/opt/yt-dlp"),
            ("MEDIA__YTDLP_MAX_CONCURRENT", "4"),
            ("MEDIA__HTTP_PROXY", "http://proxy:8080"),
            (
                "MEDIA__PROXY_ALLOW_PRIVATE_HOSTS",
                "jellyfin.lan, 192.168.1.20,, 10.0.0.0/24 ,",
            ),
            ("REALTIME__ROOM_PLAYLIST_LIMIT", "20"),
            ("AUTH__ALLOW_ANONYMOUS", "false"),
            ("AUTH__PASSWORD_MIN_LENGTH", "16"),
            ("TELEMETRY__OTEL_SERVICE_NAME", "bw-test"),
            ("TELEMETRY__LOG_FILTER", "info,bakawatch=debug"),
            ("API__PUBLIC_DOMAIN", "https://app.example"),
            ("PORT", "3999"),
            // Noise that must not become configuration.
            ("PATH", "/usr/bin:/bin"),
            ("HOME", "/home/user"),
            ("VALKEY_URL", "redis://stale:6379"),
            ("http_proxy", "http://lowercase:8080"),
            ("BAKAWATCH_CONFIG", "/etc/bakawatch.toml"),
        ],
    )
    .unwrap();
    assert_eq!(cfg.port, 3999);
    assert_eq!(cfg.store.valkey_url.as_deref(), Some(VALKEY_URL));
    assert_eq!(cfg.store.database_url, "postgres://db:5432/app");
    assert_eq!(cfg.media.ytdlp_bin, "/opt/yt-dlp");
    assert_eq!(cfg.media.ytdlp_max_concurrent, 4);
    assert_eq!(cfg.media.http_proxy.as_deref(), Some("http://proxy:8080"));
    assert_eq!(
        cfg.media.proxy_allow_private_hosts_normalized(),
        ["jellyfin.lan", "192.168.1.20", "10.0.0.0/24"]
    );
    assert_eq!(cfg.realtime.room_playlist_limit, 20);
    assert_eq!(cfg.realtime.room_action_log_limit, 500);
    assert!(!cfg.auth.allow_anonymous);
    assert_eq!(cfg.auth.password_min_length, 16);
    assert_eq!(cfg.telemetry.otel_service_name, "bw-test");
    assert_eq!(cfg.telemetry.log_directive(), "info,bakawatch=debug");
    assert_eq!(
        cfg.api.public_domain.as_deref(),
        Some("https://app.example")
    );
    cfg.validate().unwrap();
}

#[test]
fn bool_env_keeps_the_clap_spellings() {
    for (value, expected) in [
        ("true", true),
        ("false", false),
        ("1", true),
        ("0", false),
        ("yes", true),
        ("off", false),
    ] {
        let cfg = serve_env(
            &[],
            &[
                ("STORE__VALKEY_URL", VALKEY_URL),
                ("AUTH__ALLOW_ANONYMOUS", value),
            ],
        )
        .unwrap();
        assert_eq!(cfg.auth.allow_anonymous, expected, "{value}");
    }
    // An empty or unknown bool is a load error that names the variable.
    let err = serve_env(
        &[],
        &[
            ("STORE__VALKEY_URL", VALKEY_URL),
            ("AUTH__ALLOW_ANONYMOUS", ""),
        ],
    )
    .unwrap_err();
    assert!(err.to_string().contains("AUTH__ALLOW_ANONYMOUS"), "{err}");
}

#[test]
fn each_layer_overrides_the_one_below_it() {
    let dir = tempfile::tempdir().unwrap();
    let toml = dir.path().join("bakawatch.toml");
    write(
        &toml,
        // Unknown keys are ignored (no deny_unknown_fields).
        "[store]\nvalkey_url = \"redis://from-toml\"\nvalkey_op_timeout_ms = 1000\n\
         [media]\nytdlp_bin = \"from-toml\"\n[web]\nunknown = true\n",
    );
    let dotenv = dir.path().join(".env");
    write(
        &dotenv,
        "MEDIA__YTDLP_BIN=from-dotenv\nSTORE__VALKEY_OP_TIMEOUT_MS=3000\n",
    );

    // TOML only.
    let cfg = serve_all(
        &[],
        &[],
        &FileLayers {
            config: Some(toml.clone()),
            env_file: None,
        },
    )
    .unwrap();
    assert_eq!(cfg.store.valkey_url.as_deref(), Some("redis://from-toml"));
    assert_eq!(cfg.store.valkey_op_timeout_ms, 1000);
    assert_eq!(cfg.media.ytdlp_bin, "from-toml");
    assert_eq!(cfg.media.ytdlp_max_concurrent, 2, "serde default");

    // .env above TOML, env above .env, flag above env.
    let cfg = serve_all(
        &["--ytdlp-max-concurrent", "9"],
        &[
            ("STORE__VALKEY_OP_TIMEOUT_MS", "4000"),
            ("MEDIA__YTDLP_MAX_CONCURRENT", "7"),
        ],
        &FileLayers {
            config: Some(toml),
            env_file: Some(dotenv),
        },
    )
    .unwrap();
    assert_eq!(cfg.store.valkey_op_timeout_ms, 4000);
    assert_eq!(cfg.media.ytdlp_bin, "from-dotenv");
    assert_eq!(cfg.media.ytdlp_max_concurrent, 9);
    assert_eq!(cfg.port, 3000);
}

#[test]
fn no_file_layer_without_a_selection() {
    // No `--config` and no `--env-file` (and no BAKAWATCH_* variable): the
    // loader only sees the defaults, whatever happens to sit in the working
    // directory. `tests/config_cli.rs` proves the same from a real process.
    let cfg = serve_all(&[], &[], &FileLayers::default()).unwrap();
    assert_eq!(cfg.store.valkey_url, None);
    assert_eq!(
        cfg.validate().unwrap_err(),
        ConfigError::Missing("STORE__VALKEY_URL")
    );
}

#[test]
fn a_selected_but_missing_file_is_an_error_naming_it() {
    let err = serve_all(
        &[],
        &[],
        &FileLayers {
            config: Some(Path::new("/nonexistent/bakawatch.toml").to_path_buf()),
            env_file: None,
        },
    )
    .unwrap_err();
    let text = err.to_string();
    assert!(text.contains("/nonexistent/bakawatch.toml"), "{text}");
}

#[test]
fn a_bad_value_names_the_layer_and_the_key() {
    // TOML type error.
    let dir = tempfile::tempdir().unwrap();
    let toml = dir.path().join("bad.toml");
    write(&toml, "[store]\nvalkey_op_timeout_ms = \"slow\"\n");
    let err = serve_all(
        &[],
        &[],
        &FileLayers {
            config: Some(toml.clone()),
            env_file: None,
        },
    )
    .unwrap_err();
    let text = err.to_string();
    assert!(text.contains("bad.toml"), "{text}");
    assert!(text.contains("store.valkey_op_timeout_ms"), "{text}");

    // Environment type error.
    let err = serve_env(&[], &[("STORE__VALKEY_OP_TIMEOUT_MS", "slow")]).unwrap_err();
    let text = err.to_string();
    assert!(text.contains("STORE__VALKEY_OP_TIMEOUT_MS"), "{text}");
    assert!(text.contains("store.valkey_op_timeout_ms"), "{text}");
}

#[test]
fn sponsorblock_base_url_comes_from_toml_and_the_env() {
    let dir = tempfile::tempdir().unwrap();
    let toml = dir.path().join("bakawatch.toml");
    write(
        &toml,
        "[store]\nvalkey_url = \"redis://from-toml\"\n\
         [media]\nsponsorblock_base_url = \"https://sb.toml.example\"\n",
    );
    let cfg = serve_all(
        &[],
        &[],
        &FileLayers {
            config: Some(toml.clone()),
            env_file: None,
        },
    )
    .unwrap();
    assert_eq!(
        cfg.media.sponsorblock_base_url.as_deref(),
        Some("https://sb.toml.example")
    );
    let cfg = serve_all(
        &[],
        &[("MEDIA__SPONSORBLOCK_BASE_URL", "https://sb.env.example")],
        &FileLayers {
            config: Some(toml),
            env_file: None,
        },
    )
    .unwrap();
    assert_eq!(
        cfg.media.sponsorblock_base_url.as_deref(),
        Some("https://sb.env.example"),
        "the environment sits above the TOML file"
    );
    let cfg = serve_env(&[], &[("STORE__VALKEY_URL", VALKEY_URL)]).unwrap();
    assert_eq!(
        cfg.media.sponsorblock_base_url.as_deref(),
        Some("https://sponsor.ajay.app"),
        "the public API is the default"
    );
    let cfg = serve_env(
        &[],
        &[
            ("STORE__VALKEY_URL", VALKEY_URL),
            ("MEDIA__SPONSORBLOCK_BASE_URL", ""),
        ],
    )
    .unwrap();
    assert_eq!(
        cfg.media.sponsorblock_base_url.as_deref(),
        Some(""),
        "an empty value turns the fetch off (the engine drops empty bases)"
    );
}

#[test]
fn a_config_toml_in_the_directory_is_used_only_when_it_exists() {
    let dir = tempfile::tempdir().unwrap();
    assert!(
        default_config_file(dir.path()).is_none(),
        "an absent config.toml means no file layer"
    );

    let toml = dir.path().join("config.toml");
    write(
        &toml,
        "[store]\nvalkey_url = \"redis://from-default-file\"\n",
    );
    let found = default_config_file(dir.path()).expect("the file exists");
    let cfg = serve_all(
        &[],
        &[],
        &FileLayers {
            config: Some(found),
            env_file: None,
        },
    )
    .unwrap();
    assert_eq!(
        cfg.store.valkey_url.as_deref(),
        Some("redis://from-default-file")
    );
}
