//! Config behavior of the binary, tested by spawning it with per-child env
//! overrides (the parent env is never mutated).
//!
//! Covers what unit tests cannot: the real environment names, the layered
//! loader's file layers (`--config`, `--env-file`) and the precedence between
//! them, that no file is read unless selected, and the exit codes of
//! `admin create` / config errors.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::dbg_macro,
    clippy::todo,
    clippy::unimplemented,
    reason = "test code: panics and dbg output are the failure report"
)]
// Test-only crate: tests fail loudly on bugs instead of threading typed
// errors everywhere (see `Cargo.toml [lints]`).

use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

fn bin() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_bakawatch"));
    // Cleared so ambient proxy vars (commonly set on dev boxes) and any
    // stray BAKAWATCH_* variable cannot leak into assertions; every needed
    // variable is set explicitly per test.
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

/// Runs the child for a moment, then stops it and returns everything it
/// logged. The startup summary (`validate` then `config: ...`) is written
/// before the store connection is attempted, so it is in the output whether
/// the child is still running or has already given up on Valkey. Every
/// serving check uses `PORT=0` (any free port), so tests never clash.
fn run_briefly(cmd: &mut Command) -> std::process::Output {
    let mut child = spawn(cmd);
    std::thread::sleep(Duration::from_millis(1200));
    child.kill().ok();
    child.wait_with_output().unwrap()
}

fn write(path: &Path, text: &str) {
    std::fs::write(path, text).expect("write test file");
}

// The loader, not clap, now parses the environment: an empty value is a load
// error naming the variable (exit 1, not clap's 2). rune-config reports one
// problem per load, so each empty variable is checked on its own.
#[test]
fn empty_numeric_env_fails_to_load() {
    let mut cmd = bin();
    cmd.env("STORE__VALKEY_URL", "redis://127.0.0.1:9")
        .env("PORT", "");
    let out = cmd.output().unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", text(&out));
    assert!(text(&out).contains("PORT"), "{}", text(&out));
}

#[test]
fn empty_bool_env_fails_to_load() {
    let mut cmd = bin();
    cmd.env("STORE__VALKEY_URL", "redis://127.0.0.1:9")
        .env("AUTH__ALLOW_ANONYMOUS", "");
    let out = cmd.output().unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", text(&out));
    assert!(
        text(&out).contains("AUTH__ALLOW_ANONYMOUS"),
        "{}",
        text(&out)
    );
}

#[test]
fn missing_valkey_url_fails() {
    let out = bin().current_dir(std::env::temp_dir()).output().unwrap();
    assert!(!out.status.success());
    let err = text(&out);
    assert!(err.contains("STORE__VALKEY_URL"), "{err}");
}

#[test]
fn empty_valkey_url_fails_as_missing() {
    let mut cmd = bin();
    cmd.env("STORE__VALKEY_URL", "");
    let out = cmd.output().unwrap();
    assert!(!out.status.success());
    let err = text(&out);
    assert!(err.contains("STORE__VALKEY_URL"), "{err}");
}

#[test]
fn non_redis_valkey_url_is_refused() {
    let mut cmd = bin();
    cmd.env("STORE__VALKEY_URL", "http://valkey:6379");
    let out = cmd.output().unwrap();
    assert!(!out.status.success());
    let err = text(&out);
    assert!(err.contains("redis://"), "{err}");
}

#[test]
fn no_room_creators_refuses_to_start() {
    let mut cmd = bin();
    cmd.env("STORE__VALKEY_URL", "redis://127.0.0.1:9")
        .env("AUTH__LOCAL_AUTH_ENABLED", "false")
        .env("AUTH__ALLOW_ANONYMOUS", "false");
    let out = cmd.output().unwrap();
    assert!(!out.status.success());
    let err = text(&out);
    assert!(err.contains("nobody could create rooms"), "{err}");
}

#[test]
fn admin_create_without_valkey_url_is_a_config_error() {
    // admin CLI implemented the command: a valid username with no store to talk
    // to is a config error (exit 1), not the unimplemented-placeholder path.
    let out = bin()
        .current_dir(std::env::temp_dir())
        .arg("admin")
        .arg("create")
        .arg("alice")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", text(&out));
    let err = text(&out);
    assert!(err.contains("STORE__VALKEY_URL"), "{err}");
}

#[test]
fn proxy_set_and_no_secret_leak() {
    // Only the `MEDIA__*` settings are read into config; the lowercase
    // spellings are left to reqwest's `Proxy::from_environment` at the HTTP
    // client layer.
    let mut cmd = bin();
    cmd.env("STORE__VALKEY_URL", "redis://:s3cret@127.0.0.1:9")
        .env("PORT", "0")
        .env("MEDIA__HTTP_PROXY", "http://u:p@proxy:9")
        .env("AUTH__OIDC_ISSUER", "https://id.example/")
        .env("AUTH__OIDC_CLIENT_ID", "cid")
        .env("AUTH__OIDC_CLIENT_SECRET", "s3cret")
        .env("AUTH__OIDC_REDIRECT_URL", "https://app.example/cb");
    let out = run_briefly(&mut cmd);
    let err = text(&out);
    // Proxy picked up (reported set, value hidden).
    assert!(err.contains("proxy={http:true"), "{err}");
    assert!(err.contains("oidc_enabled=true"), "{err}");
    // No secret material in the startup log.
    assert!(!err.contains("s3cret"), "{err}");
    assert!(!err.contains("u:p"), "{err}");
}

#[test]
fn plain_proxy_env_is_not_a_setting() {
    // `HTTP_PROXY` (the old name) and the lowercase spelling are no longer
    // configuration; reqwest still honors them at the HTTP client layer.
    let mut cmd = bin();
    cmd.env("STORE__VALKEY_URL", "redis://127.0.0.1:9")
        .env("PORT", "0")
        .env("HTTP_PROXY", "http://proxy:9")
        .env("http_proxy", "http://proxy:9");
    let out = run_briefly(&mut cmd);
    let err = text(&out);
    assert!(err.contains("proxy={http:false"), "{err}");
}

#[test]
fn stray_dotenv_and_toml_in_the_working_directory_are_not_read() {
    // SYNC-235: production never reads a `.env` or a project file unless one
    // is named. Both files here would make the server start if they were
    // read.
    let dir = tempfile::tempdir().unwrap();
    write(
        &dir.path().join(".env"),
        "STORE__VALKEY_URL=redis://127.0.0.1:9\n",
    );
    write(
        &dir.path().join("bakawatch.toml"),
        "[store]\nvalkey_url = \"redis://127.0.0.1:9\"\n",
    );
    let out = bin().current_dir(dir.path()).output().unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", text(&out));
    assert!(text(&out).contains("STORE__VALKEY_URL"), "{}", text(&out));
}

#[test]
fn config_flag_reads_the_toml_layer() {
    let dir = tempfile::tempdir().unwrap();
    let toml = dir.path().join("bakawatch.toml");
    write(
        &toml,
        "port = 0\n[store]\nvalkey_url = \"redis://127.0.0.1:9\"\n\
         [web]\nunknown_key = true\n",
    );
    let mut cmd = bin();
    cmd.args(["--config", toml.to_str().unwrap()]);
    let out = run_briefly(&mut cmd);
    let err = text(&out);
    assert!(err.contains("valkey=redis://127.0.0.1:9"), "{err}");
}

#[test]
fn env_beats_the_toml_layer() {
    let dir = tempfile::tempdir().unwrap();
    let toml = dir.path().join("bakawatch.toml");
    // A rejected URL in the file: startup only succeeds when the env layer
    // wins over it.
    write(
        &toml,
        "port = 0\n[store]\nvalkey_url = \"http://from-file:6379\"\n",
    );
    let mut cmd = bin();
    cmd.args(["--config", toml.to_str().unwrap()])
        .env("STORE__VALKEY_URL", "redis://127.0.0.1:9");
    let out = run_briefly(&mut cmd);
    assert!(
        text(&out).contains("valkey=redis://127.0.0.1:9"),
        "{}",
        text(&out)
    );
}

#[test]
fn env_file_flag_reads_only_when_given() {
    // A `.env` in the working directory is the case that used to be loaded
    // implicitly. It is read only when it is named.
    let dir = tempfile::tempdir().unwrap();
    let env_file = dir.path().join(".env");
    write(&env_file, "PORT=0\nSTORE__VALKEY_URL=redis://127.0.0.1:9\n");
    let mut cmd = bin();
    cmd.current_dir(dir.path())
        .args(["--env-file", env_file.to_str().unwrap()]);
    let out = run_briefly(&mut cmd);
    assert!(
        text(&out).contains("valkey=redis://127.0.0.1:9"),
        "{}",
        text(&out)
    );

    // Without the flag the same file is ignored.
    let out = bin().current_dir(dir.path()).output().unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", text(&out));
    assert!(text(&out).contains("STORE__VALKEY_URL"), "{}", text(&out));
}

#[test]
fn missing_config_file_is_named() {
    let out = bin()
        .args(["--config", "/nonexistent/bakawatch.toml"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", text(&out));
    assert!(
        text(&out).contains("/nonexistent/bakawatch.toml"),
        "{}",
        text(&out)
    );
}
