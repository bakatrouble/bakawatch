//! Serve-settings tests: flags through the clap surface, then every loader
//! layer through [`load_with`]. Process env is never mutated here (edition
//! 2024 makes `set_var` unsafe, and tests run in parallel): the env layer is
//! fed explicit pairs, and the file layers use `tempfile`. The spawned-binary
//! behavior (real env names, exit codes) is covered by `tests/config_cli.rs`.

use std::path::Path;

use clap::Parser;
use rune_config::ConfigErrors;

use bakawatch::cli::{AdminCommand, Cli, Commands};
use bakawatch::config::{ConfigError, FileLayers, ServeArgs, load_with};

mod jellyfin;
mod layers;
mod trusted_proxies;

const VALKEY_URL: &str = "redis://valkey:6379";

fn parse(args: &[&str]) -> Cli {
    let mut command_line = vec!["bakawatch"];
    command_line.extend(args);
    Cli::try_parse_from(command_line).unwrap()
}

/// Settings from flags only: defaults plus the flags, no env, no files.
fn serve_cfg(args: &[&str]) -> ServeArgs {
    parse(args).serve.settings().unwrap()
}

/// Settings from flags plus env pairs, no files.
fn serve_env(args: &[&str], vars: &[(&str, &str)]) -> Result<ServeArgs, ConfigErrors> {
    let flags = parse(args).serve;
    load_with(&flags, &FileLayers::default(), pairs(vars)).map(|loaded| loaded.config)
}

/// Settings from flags, env pairs, and (optionally) the two files.
fn serve_all(
    args: &[&str],
    vars: &[(&str, &str)],
    files: &FileLayers,
) -> Result<ServeArgs, ConfigErrors> {
    let flags = parse(args).serve;
    load_with(&flags, files, pairs(vars)).map(|loaded| loaded.config)
}

fn pairs(vars: &[(&str, &str)]) -> Vec<(String, String)> {
    vars.iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

fn write(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap();
}

#[test]
fn no_subcommand_means_serve() {
    let cli = parse(&["--valkey-url", VALKEY_URL]);
    assert!(cli.command.is_none());
    assert_eq!(cli.serve.port, None);
    assert_eq!(serve_cfg(&["--valkey-url", VALKEY_URL]).port, 3000);
}

#[test]
fn serve_subcommand_parses() {
    let cli = parse(&["serve", "--valkey-url", VALKEY_URL, "--port", "3999"]);
    assert!(matches!(cli.command, Some(Commands::Serve(_))));
    if let Some(Commands::Serve(flags)) = cli.command {
        assert_eq!(flags.port, Some(3999));
        assert_eq!(flags.settings().unwrap().port, 3999);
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
    // Requiredness is enforced in `validate` (not by the loader) so `admin
    // create` and `--help` work without any serve settings.
    let cfg = parse(&[]).serve.settings().unwrap();
    assert_eq!(
        cfg.validate().unwrap_err(),
        ConfigError::Missing("STORE__VALKEY_URL")
    );
}

#[test]
fn bounds_are_rejected_by_validate_for_every_layer() {
    // Ranges live in `validate`, so a flag and an environment value get the
    // same rule and the same message.
    for (flag_env, bad) in [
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
        let flag_cfg = serve_cfg(&["--valkey-url", VALKEY_URL, flag_env, bad]);
        assert!(flag_cfg.validate().is_err(), "{flag_env}={bad} should fail");
    }
    for (var, bad) in [
        ("MEDIA__YTDLP_MAX_CONCURRENT", "0"),
        ("MEDIA__YTDLP_TIMEOUT_MS", "999"),
        ("REALTIME__ROOM_PARTICIPANTS_LIMIT", "101"),
        ("AUTH__PASSWORD_MIN_LENGTH", "7"),
        ("STORE__VALKEY_OP_TIMEOUT_MS", "60001"),
    ] {
        let cfg = serve_env(
            &["--valkey-url", VALKEY_URL],
            &[(var, bad), ("STORE__VALKEY_URL", VALKEY_URL)],
        )
        .unwrap();
        assert!(cfg.validate().is_err(), "{var}={bad} should fail");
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
    assert_eq!(cfg.media.ytdlp_timeout_ms, 1000);
    assert_eq!(cfg.auth.password_min_length, 8);
    assert_eq!(cfg.store.valkey_op_timeout_ms, 1);
    cfg.validate().unwrap();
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
        cfg.media.proxy_allow_private_hosts_normalized(),
        ["jellyfin.lan", "192.168.1.20", "10.0.0.0/24"]
    );
}

#[test]
fn explicit_proxy_value_is_kept() {
    // An explicit value (flag here, `MEDIA__HTTPS_PROXY` in production) is
    // used as-is. Only the `MEDIA__*` settings are read; the lowercase
    // spellings are left to reqwest's `Proxy::from_environment`.
    let cfg = serve_cfg(&[
        "--valkey-url",
        VALKEY_URL,
        "--https-proxy",
        "http://upper:8080",
    ]);
    assert_eq!(cfg.media.https_proxy.as_deref(), Some("http://upper:8080"));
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
    assert!(cfg.auth.oidc_enabled());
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
    assert!(!partial.auth.oidc_enabled());
    partial.validate().unwrap();
}

#[test]
fn valkey_scheme_is_checked() {
    let bad = serve_cfg(&["--valkey-url", "http://valkey:6379"]);
    assert!(matches!(
        bad.validate(),
        Err(ConfigError::Invalid {
            key: "STORE__VALKEY_URL",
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
    cfg.store.valkey_url = Some("   ".to_owned());
    assert_eq!(
        cfg.validate().unwrap_err(),
        ConfigError::Missing("STORE__VALKEY_URL")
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
        cfg.store.database_url = bad.to_owned();
        assert!(
            matches!(
                cfg.validate(),
                Err(ConfigError::Invalid {
                    key: "STORE__DATABASE_URL",
                    ..
                })
            ),
            "{bad:?} should fail"
        );
    }
}

#[test]
fn empty_oidc_values_count_as_disabled() {
    // Empty `AUTH__OIDC_*` values are not configured URLs/ids: OIDC stays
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
    assert!(!cfg.auth.oidc_enabled());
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
fn source_report_names_the_layer_and_hides_secrets() {
    let flags = parse(&[]).serve;
    let loaded = load_with(
        &flags,
        &FileLayers::default(),
        pairs(&[
            ("STORE__VALKEY_URL", "redis://:pw@valkey:6379"),
            ("STORE__DATABASE_URL", "postgres://u:pw@db:5432/app"),
            ("MEDIA__HTTP_PROXY", "http://u:pw@proxy:8080"),
            ("AUTH__OIDC_CLIENT_SECRET", "hunter2"),
            ("AUTH__ALLOW_ANONYMOUS", "false"),
        ]),
    )
    .unwrap();
    let report = &loaded.report;
    for secret in ["pw", "hunter2", "valkey:6379", "db:5432"] {
        assert!(!report.contains(secret), "{secret} in {report}");
    }
    assert!(
        report.contains("AUTH__ALLOW_ANONYMOUS"),
        "layer named: {report}"
    );
    assert!(report.contains("auth.oidc_client_secret"), "{report}");
}

#[test]
fn log_filter_parses_both_documented_forms() {
    let verbose = serve_cfg(&[
        "--valkey-url",
        VALKEY_URL,
        "--log-filter",
        "info,bakawatch=debug",
    ]);
    assert_eq!(verbose.telemetry.log_directive(), "info,bakawatch=debug");
    let trace = serve_cfg(&[
        "--valkey-url",
        VALKEY_URL,
        "--log-filter",
        "info,bakawatch=trace",
    ]);
    assert_eq!(trace.telemetry.log_directive(), "info,bakawatch=trace");
}
