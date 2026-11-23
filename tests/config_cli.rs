//! Env-var behavior of the clap config, tested by spawning the binary
//! with per-child env overrides (the parent env is never mutated).
//!
//! Covers what unit tests cannot: env names, default clap handling of
//! empty values (numbers/bools fail parsing, exit code 2), and the
//! exit codes of `admin create` / config errors.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::dbg_macro,
    clippy::todo,
    clippy::unimplemented
)]
// Test-only crate: tests fail loudly on bugs instead of threading typed
// errors everywhere (see `Cargo.toml [lints]`).

use std::process::{Child, Command, Stdio};
use std::time::Duration;

fn bin() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_bakawatch"));
    // Cleared so ambient proxy vars (commonly set on dev boxes) cannot leak
    // into assertions; every needed variable is set explicitly per test.
    cmd.env_clear();
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    cmd
}

fn spawn(cmd: &mut Command) -> Child {
    cmd.spawn().expect("spawn bakawatch")
}

/// Combined stdout + stderr (tracing logs to stdout by default).
fn text(out: &std::process::Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

fn serving_child(cmd: &mut Command) -> Child {
    let child = spawn(cmd);
    std::thread::sleep(Duration::from_millis(1200));
    child
}

#[test]
fn empty_numeric_and_bool_env_fails_to_parse() {
    // Default clap behavior: an empty value goes to the value parser,
    // so numbers and strict bools fail parsing (exit code 2).
    let mut cmd = bin();
    cmd.env("VALKEY_URL", "redis://127.0.0.1:9")
        .env("PORT", "")
        .env("ALLOW_ANONYMOUS", "");
    let out = cmd.output().unwrap();
    assert_eq!(out.status.code(), Some(2), "{}", text(&out));
}

#[test]
fn missing_valkey_url_fails() {
    // Outside the project root: a dev `.env` in the working directory sets VALKEY_URL.
    let out = bin().current_dir(std::env::temp_dir()).output().unwrap();
    assert!(!out.status.success());
    let err = text(&out);
    assert!(
        err.contains("VALKEY_URL") || err.contains("valkey-url"),
        "{err}"
    );
}

#[test]
fn empty_valkey_url_fails_as_missing() {
    let mut cmd = bin();
    cmd.env("VALKEY_URL", "");
    let out = cmd.output().unwrap();
    assert!(!out.status.success());
    let err = text(&out);
    assert!(
        err.contains("VALKEY_URL") || err.contains("valkey-url"),
        "{err}"
    );
}

#[test]
fn non_redis_valkey_url_is_refused() {
    let mut cmd = bin();
    cmd.env("VALKEY_URL", "http://valkey:6379");
    let out = cmd.output().unwrap();
    assert!(!out.status.success());
    let err = text(&out);
    assert!(err.contains("redis://"), "{err}");
}

#[test]
fn no_room_creators_refuses_to_start() {
    let mut cmd = bin();
    cmd.env("VALKEY_URL", "redis://127.0.0.1:9")
        .env("LOCAL_AUTH_ENABLED", "false")
        .env("ALLOW_ANONYMOUS", "false");
    let out = cmd.output().unwrap();
    assert!(!out.status.success());
    let err = text(&out);
    assert!(err.contains("nobody could create rooms"), "{err}");
}

#[test]
fn admin_create_without_valkey_url_is_a_config_error() {
    // A06 implemented the command: a valid username with no store to talk
    // to is a config error (exit 1), not the unimplemented-placeholder path (exit 2).
    let out = bin()
        .current_dir(std::env::temp_dir())
        .arg("admin")
        .arg("create")
        .arg("alice")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", text(&out));
    let err = text(&out);
    assert!(err.contains("VALKEY_URL"), "{err}");
}

#[test]
fn proxy_set_and_no_secret_leak() {
    // Only the uppercase names are read into config here; the lowercase
    // spellings are left to reqwest's `Proxy::from_environment` at the
    // HTTP client layer.
    let mut cmd = bin();
    cmd.env("VALKEY_URL", "redis://:s3cret@127.0.0.1:9")
        .env("PORT", "3991")
        .env("HTTP_PROXY", "http://u:p@proxy:9")
        .env("OIDC_ISSUER", "https://id.example/")
        .env("OIDC_CLIENT_ID", "cid")
        .env("OIDC_CLIENT_SECRET", "s3cret")
        .env("OIDC_REDIRECT_URL", "https://app.example/cb");
    let mut child = serving_child(&mut cmd);
    assert!(child.try_wait().unwrap().is_none());
    child.kill().ok();
    let out = child.wait_with_output().unwrap();
    let err = text(&out);
    // Proxy picked up (reported set, value hidden).
    assert!(err.contains("proxy={http:true"), "{err}");
    assert!(err.contains("oidc_enabled=true"), "{err}");
    // No secret material in the startup log.
    assert!(!err.contains("s3cret"), "{err}");
    assert!(!err.contains("u:p"), "{err}");
}

#[test]
fn lowercase_proxy_is_ignored_by_config() {
    // Lowercase-only proxy env is not read into config (uppercase only);
    // reqwest still honors it at the HTTP client layer.
    let mut cmd = bin();
    cmd.env("VALKEY_URL", "redis://127.0.0.1:9")
        .env("PORT", "3992")
        .env("http_proxy", "http://proxy:9"); // lowercase only
    let mut child = serving_child(&mut cmd);
    assert!(child.try_wait().unwrap().is_none());
    child.kill().ok();
    let out = child.wait_with_output().unwrap();
    let err = text(&out);
    assert!(err.contains("proxy={http:false"), "{err}");
}
