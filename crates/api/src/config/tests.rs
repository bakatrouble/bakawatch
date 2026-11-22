//! Config tests. Process env is never mutated here (edition 2024 makes `set_var`
//! unsafe, and tests run in parallel): flag-based behavior goes through
//! `Cli::try_parse_from`; env-var behavior (env names, exit codes of `admin create`
//! and config errors) is covered by `tests/config_cli.rs`, which spawns the binary
//! with per-child env overrides.

use clap::Parser;

use super::{AdminCommand, Cli, Commands, ConfigError, ServeConfig};

const VALKEY_URL: &str = "redis://valkey:6379";

fn parse(args: &[&str]) -> Cli {
    let mut command_line = vec!["bakasync"];
    command_line.extend(args);
    Cli::try_parse_from(command_line).unwrap()
}

/// Parse serve flags, then run the same post-parse steps as `main`.
fn serve_cfg(args: &[&str]) -> ServeConfig {
    let mut cfg = parse(args).serve;
    cfg.normalize();
    cfg
}

#[test]
fn defaults_match_documented_section_5() {
    // NOTE: proxy fields are intentionally not asserted here; the runner
    // may set `HTTP_PROXY` etc. Proxy behavior is covered by
    // `tests/config_cli.rs` with a cleared environment.
    let cfg = serve_cfg(&["--valkey-url", VALKEY_URL]);
    assert_eq!(cfg.port, 3000);
    assert_eq!(cfg.valkey_url.as_deref(), Some(VALKEY_URL));
    assert_eq!(cfg.public_domain, None);
    assert_eq!(cfg.embed_frame_ancestors, None);
    assert_eq!(cfg.ytdlp_bin, "yt-dlp");
    assert_eq!(cfg.ytdlp_max_concurrent, 2);
    assert_eq!(cfg.ytdlp_timeout_ms, 30_000);
    assert!(!cfg.youtube_caption_enrich);
    assert!(!cfg.youtube_iframe_default);
    assert_eq!(cfg.room_participants_limit, 100);
    assert_eq!(cfg.temp_room_sweep_interval_secs, 600);
    assert_eq!(cfg.room_playlist_limit, 50);
    assert_eq!(cfg.room_action_log_limit, 500);
    assert_eq!(cfg.playlist_import_max_items, 50);
    assert_eq!(cfg.password_min_length, 12);
    assert_eq!(cfg.valkey_op_timeout_ms, 2000);
    assert_eq!(cfg.proxy_allow_private_hosts, [] as [String; 0]);
    assert_eq!(cfg.database_url, "sqlite://data/bakasync.db");
    assert_eq!(cfg.database_url_resolved(), "sqlite://data/bakasync.db");
    assert!(!cfg.oidc_enabled());
    assert!(cfg.local_auth_enabled);
    assert!(cfg.allow_anonymous);
}

#[test]
fn no_subcommand_means_serve() {
    let cli = parse(&["--valkey-url", VALKEY_URL]);
    assert!(cli.command.is_none());
    assert_eq!(cli.serve.port, 3000);
}

#[test]
fn serve_subcommand_parses() {
    let cli = parse(&["serve", "--valkey-url", VALKEY_URL, "--port", "3999"]);
    assert!(matches!(cli.command, Some(Commands::Serve(_))));
    if let Some(Commands::Serve(cfg)) = cli.command {
        assert_eq!(cfg.port, 3999);
    }
}

#[test]
fn admin_create_parses() {
    let cli = parse(&["admin", "create", "alice"]);
    assert!(matches!(
        cli.command,
        Some(Commands::Admin {
            cmd: AdminCommand::Create { .. }
        })
    ));
    if let Some(Commands::Admin { cmd }) = cli.command {
        assert_eq!(
            cmd,
            AdminCommand::Create {
                username: "alice".to_owned()
            }
        );
    }
}

#[test]
fn valkey_url_is_required() {
    // NOTE: passes only when the ambient environment has no VALKEY_URL set,
    // which holds for a normal dev/CI shell (env is never mutated here).
    // Requiredness is enforced in `validate` (not by clap) so `admin create`
    // and `--help` work without any serve env set.
    let mut cfg = parse(&[]).serve;
    cfg.normalize();
    assert_eq!(
        cfg.validate().unwrap_err(),
        ConfigError::Missing("VALKEY_URL")
    );
}

#[test]
fn bounds_are_rejected() {
    for (flag, bad) in [
        ("--ytdlp-max-concurrent", "0"),
        ("--ytdlp-timeout-ms", "999"),
        ("--ytdlp-timeout-ms", "120001"),
        ("--room-participants-limit", "0"),
        ("--room-participants-limit", "101"),
        ("--room-playlist-limit", "0"),
        ("--room-playlist-limit", "201"),
        ("--room-action-log-limit", "0"),
        ("--room-action-log-limit", "1001"),
        ("--password-min-length", "7"),
        ("--valkey-op-timeout-ms", "0"),
        ("--valkey-op-timeout-ms", "60001"),
    ] {
        assert!(
            Cli::try_parse_from(["bakasync", "--valkey-url", VALKEY_URL, flag, bad]).is_err(),
            "{flag}={bad} should fail"
        );
    }
    // Edges are accepted.
    let cfg = serve_cfg(&[
        "--valkey-url",
        VALKEY_URL,
        "--ytdlp-max-concurrent",
        "1",
        "--ytdlp-timeout-ms",
        "1000",
        "--room-participants-limit",
        "1",
        "--room-playlist-limit",
        "200",
        "--room-action-log-limit",
        "1000",
        "--password-min-length",
        "8",
        "--valkey-op-timeout-ms",
        "1",
    ]);
    assert_eq!(cfg.ytdlp_timeout_ms, 1000);
    assert_eq!(cfg.password_min_length, 8);
    assert_eq!(cfg.valkey_op_timeout_ms, 1);
    cfg.validate().unwrap();
}

#[test]
fn bools_are_strict_case_insensitive() {
    let cfg = serve_cfg(&[
        "--valkey-url",
        VALKEY_URL,
        "--allow-anonymous",
        "TRUE",
        "--local-auth-enabled",
        "False",
    ]);
    assert!(cfg.allow_anonymous);
    assert!(!cfg.local_auth_enabled);
    for bad in ["yes", "1", "0", "on", "off"] {
        assert!(
            Cli::try_parse_from([
                "bakasync",
                "--valkey-url",
                VALKEY_URL,
                "--allow-anonymous",
                bad
            ])
            .is_err(),
            "{bad:?} should fail"
        );
    }
}

#[test]
fn proxy_hosts_split_trim_drop_empty() {
    let cfg = serve_cfg(&[
        "--valkey-url",
        VALKEY_URL,
        "--proxy-allow-private-hosts",
        "jellyfin.lan, 192.168.1.20,, 10.0.0.0/24 ,",
    ]);
    assert_eq!(
        cfg.proxy_allow_private_hosts,
        ["jellyfin.lan", "192.168.1.20", "10.0.0.0/24"]
    );
}

#[test]
fn explicit_proxy_value_is_kept() {
    // An explicit value (flag here, `HTTPS_PROXY` in production) is used
    // as-is. Only the uppercase names are read; the lowercase spellings
    // are left to reqwest's `Proxy::from_environment`.
    let cfg = serve_cfg(&[
        "--valkey-url",
        VALKEY_URL,
        "--https-proxy",
        "http://upper:8080",
    ]);
    assert_eq!(cfg.https_proxy.as_deref(), Some("http://upper:8080"));
}

#[test]
fn refuses_start_when_nobody_can_create_rooms() {
    let cfg = serve_cfg(&[
        "--valkey-url",
        VALKEY_URL,
        "--local-auth-enabled",
        "false",
        "--allow-anonymous",
        "false",
    ]);
    assert_eq!(cfg.validate().unwrap_err(), ConfigError::NoRoomCreators);

    // Any single creation path rescues startup.
    for extra in [
        vec!["--local-auth-enabled", "true", "--allow-anonymous", "false"],
        vec!["--local-auth-enabled", "false", "--allow-anonymous", "true"],
    ] {
        let mut args = vec!["--valkey-url", VALKEY_URL];
        args.extend(extra);
        serve_cfg(&args).validate().unwrap();
    }
    let cfg = serve_cfg(&[
        "--valkey-url",
        VALKEY_URL,
        "--local-auth-enabled",
        "false",
        "--allow-anonymous",
        "false",
        "--oidc-issuer",
        "https://id.example/",
        "--oidc-client-id",
        "id",
        "--oidc-client-secret",
        "secret",
        "--oidc-redirect-url",
        "https://app.example/cb",
    ]);
    assert!(cfg.oidc_enabled());
    cfg.validate().unwrap();
}

#[test]
fn oidc_partial_is_disabled_not_error() {
    let partial = serve_cfg(&[
        "--valkey-url",
        VALKEY_URL,
        "--oidc-issuer",
        "https://id.example/",
        "--oidc-client-id",
        "id",
        "--oidc-client-secret",
        "secret",
    ]);
    assert!(!partial.oidc_enabled());
    partial.validate().unwrap();
}

#[test]
fn valkey_scheme_is_checked() {
    let bad = serve_cfg(&["--valkey-url", "http://valkey:6379"]);
    assert!(matches!(
        bad.validate(),
        Err(ConfigError::Invalid {
            key: "VALKEY_URL",
            ..
        })
    ));
    serve_cfg(&["--valkey-url", "rediss://valkey:6379"])
        .validate()
        .unwrap();
}

#[test]
fn empty_valkey_is_reported_missing() {
    // An empty value is not a URL, so `validate` reports it as missing.
    let mut cfg = serve_cfg(&["--valkey-url", VALKEY_URL]);
    cfg.valkey_url = Some("   ".to_owned());
    assert_eq!(
        cfg.validate().unwrap_err(),
        ConfigError::Missing("VALKEY_URL")
    );
}

#[test]
fn database_url_accepts_sqlite_and_postgres_and_rejects_the_rest() {
    serve_cfg(&["--valkey-url", VALKEY_URL]).validate().unwrap();
    for good in [
        "sqlite:///tmp/x.db",
        "postgres://db:5432/app",
        "postgres://user:pass@db:5432/app?sslmode=require",
    ] {
        serve_cfg(&["--valkey-url", VALKEY_URL, "--database-url", good])
            .validate()
            .unwrap();
    }
    for bad in ["", "   ", "mysql://db/app", "redis://db/0"] {
        let mut cfg = serve_cfg(&["--valkey-url", VALKEY_URL]);
        cfg.database_url = bad.to_owned();
        assert!(
            matches!(
                cfg.validate(),
                Err(ConfigError::Invalid {
                    key: "DATABASE_URL",
                    ..
                })
            ),
            "{bad:?} should fail"
        );
    }
}

#[test]
fn empty_oidc_values_count_as_disabled() {
    // Empty `OIDC_*` values are not configured URLs/ids: OIDC stays
    // disabled instead of counting as enabled.
    let cfg = serve_cfg(&[
        "--valkey-url",
        VALKEY_URL,
        "--oidc-issuer",
        "",
        "--oidc-client-id",
        "",
        "--oidc-client-secret",
        "",
        "--oidc-redirect-url",
        "",
    ]);
    assert!(!cfg.oidc_enabled());
    cfg.validate().unwrap();
}

#[test]
fn summary_never_leaks_secrets() {
    let cfg = serve_cfg(&[
        "--valkey-url",
        "redis://:s3cret@valkey:6379",
        "--oidc-issuer",
        "https://id.example/",
        "--oidc-client-id",
        "cid",
        "--oidc-client-secret",
        "s3cret",
        "--oidc-redirect-url",
        "https://app.example/cb",
        "--http-proxy",
        "http://u:p@proxy:8080",
    ]);
    let summary = cfg.summary();
    assert!(!summary.contains("s3cret"), "{summary}");
    assert!(!summary.contains("u:p"), "{summary}");
    assert_eq!(cfg.redacted_valkey_url(), "redis://***@valkey:6379");
}

#[test]
fn log_filter_defaults_to_info_and_parses_both_forms() {
    let cfg = serve_cfg(&["--valkey-url", VALKEY_URL]);
    assert_eq!(cfg.log_directive(), "info");
    // Both documented forms parse as EnvFilters (no panic, no error).
    let _ = cfg.parse_log_filter();
    let verbose = serve_cfg(&[
        "--valkey-url",
        VALKEY_URL,
        "--log-filter",
        "info,bakasync=debug",
    ]);
    assert_eq!(verbose.log_directive(), "info,bakasync=debug");
    let _ = verbose.parse_log_filter();
    let trace = serve_cfg(&[
        "--valkey-url",
        VALKEY_URL,
        "--log-filter",
        "info,bakasync=trace",
    ]);
    let _ = trace.parse_log_filter();
    // Blank falls back to info; garbage falls back instead of panicking.
    let mut blank = serve_cfg(&["--valkey-url", VALKEY_URL]);
    blank.log_filter = "   ".to_owned();
    assert_eq!(blank.log_directive(), "info");
    blank.log_filter = "[[[not a filter".to_owned();
    let _ = blank.parse_log_filter();
}

#[test]
fn otlp_signal_url_appends_each_path_once() {
    use super::serve::otlp_signal_url;
    assert_eq!(
        otlp_signal_url("https://api.uptrace.dev/", "/v1/traces"),
        "https://api.uptrace.dev/v1/traces"
    );
    assert_eq!(
        otlp_signal_url("http://alloy:4318", "/v1/logs"),
        "http://alloy:4318/v1/logs"
    );
}
