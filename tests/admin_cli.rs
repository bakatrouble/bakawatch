//! A06 admin CLI tests: decision logic on fakes (fast) plus one ignored
//! live-Valkey test that runs the real binary.
//!
//! The live test needs Valkey:
//! `VALKEY_TEST_URL=redis://127.0.0.1:<free port> cargo test --test admin_cli -- --ignored`
//! (start Valkey with
//! `docker run -d --rm -p 127.0.0.1:<free port>:6379 valkey/valkey:9.1-alpine`,
//! then `docker stop <id>`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::dbg_macro,
    clippy::todo,
    clippy::unimplemented
)]
// Test-only crate: tests fail loudly on bugs instead of threading typed
// errors everywhere (see `Cargo.toml [lints]`).

use std::io::Write as _;
use std::process::{Command, Stdio};

use bakawatch::cli::admin::{AUDIT_ACTOR_CLI, AdminError, AdminOutcome, audit_entry, ensure_admin};
use bakawatch_auth::local::{hash_password, verify_password};
use bakawatch_store::admin::AdminBackend;
use bakawatch_store::cli_admin::AdminStore as _;
use bakawatch_store::sql::SqlStore;
use bakawatch_store::test_helpers::{live_sql, live_valkey};

/// Canned [`PasswordReader`](bakawatch::cli::admin::PasswordReader) for tests.
#[derive(Debug, Clone)]
struct FakePasswordReader(Result<String, AdminError>);

impl FakePasswordReader {
    /// Reader that returns `password`.
    fn password(password: &str) -> Self {
        Self(Ok(password.to_owned()))
    }

    /// Reader that fails with `err` (e.g. a simulated mismatch).
    fn failure(err: AdminError) -> Self {
        Self(Err(err))
    }
}

impl bakawatch::cli::admin::PasswordReader for FakePasswordReader {
    fn read_password(&self) -> Result<String, AdminError> {
        self.0.clone()
    }
}

/// Seed an account row (stands in for A01 registration). Returns the uid.
async fn seed(store: &SqlStore, username: &str, password_hash: &str, role: &str) -> String {
    use bakawatch_store::accounts::{RegisterOutcome, register_account};
    let uid = match register_account(store, username, password_hash)
        .await
        .unwrap()
    {
        RegisterOutcome::Created { uid } => uid,
        RegisterOutcome::NameTaken => panic!("fresh name taken"),
    };
    AdminBackend::set_site_role(store, &uid, role)
        .await
        .unwrap();
    uid
}

const MIN_LEN: u32 = 12;

/// Combined stdout + stderr of a finished child.
fn text(out: &std::process::Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

/// Parse one audit JSON entry into its (actor, action, target) fields.
fn audit_fields(entry: &str) -> (String, String, String, u64) {
    let v: serde_json::Value = serde_json::from_str(entry).expect("audit entry is JSON");
    (
        v["actor"].as_str().unwrap().to_owned(),
        v["action"].as_str().unwrap().to_owned(),
        v["target"].as_str().unwrap().to_owned(),
        v["time"].as_u64().expect("time is a unix timestamp"),
    )
}

#[tokio::test]
async fn existing_account_is_promoted_and_keeps_password() {
    let valkey = live_valkey().await;
    let store = live_sql(&valkey.store).await;
    let old_hash = hash_password("old-password-xyz").unwrap();
    seed(&store, "Alice", &old_hash, "user").await;
    // The reader must not be touched on the promote path.
    let never = FakePasswordReader::failure(AdminError::Store("must not be called".to_owned()));

    let outcome = ensure_admin(&store, &never, "ALICE", MIN_LEN)
        .await
        .expect("promote succeeds");
    assert_eq!(outcome, AdminOutcome::Promoted);

    let row = store.find_by_name("alice").await.unwrap().unwrap();
    assert_eq!(row.site_role, "admin");
    assert!(verify_password("old-password-xyz", &row.password_hash));
    assert_eq!(row.password_hash, old_hash, "hash untouched");

    let audit = audit_entries(&store).await;
    assert_eq!(audit.len(), 1);
    let (actor, action, target, time) = audit_fields(&audit[0]);
    assert_eq!(
        (actor.as_str(), action.as_str(), target.as_str()),
        (AUDIT_ACTOR_CLI, "admin.promote", "ALICE")
    );
    assert!(time > 0);
}

#[tokio::test]
async fn missing_account_is_created_as_admin() {
    let valkey = live_valkey().await;
    let store = live_sql(&valkey.store).await;
    let reader = FakePasswordReader::password("a-brand-new-password-1");

    let outcome = ensure_admin(&store, &reader, "Bob", MIN_LEN)
        .await
        .expect("create succeeds");
    assert_eq!(outcome, AdminOutcome::Created);

    let row = store.find_by_name("bOB").await.unwrap().unwrap();
    assert_eq!(row.username, "Bob", "case preserved for display");
    assert_eq!(row.site_role, "admin");
    assert!(verify_password(
        "a-brand-new-password-1",
        &row.password_hash
    ));

    let audit = audit_entries(&store).await;
    assert_eq!(audit.len(), 1);
    let (actor, action, target, _) = audit_fields(&audit[0]);
    assert_eq!(
        (actor.as_str(), action.as_str(), target.as_str()),
        (AUDIT_ACTOR_CLI, "admin.create", "Bob")
    );
}

#[tokio::test]
async fn short_password_is_rejected_and_stores_nothing() {
    let valkey = live_valkey().await;
    let store = live_sql(&valkey.store).await;
    let reader = FakePasswordReader::password("short");

    let err = ensure_admin(&store, &reader, "Carol", MIN_LEN)
        .await
        .expect_err("short password must fail");
    assert_eq!(err.exit_code(), 2);
    assert!(err.message().contains("at least 12"), "{}", err.message());
    assert_eq!(store.find_by_name("Carol").await.unwrap(), None);
    assert_eq!(audit_entries(&store).await, [] as [std::string::String; 0]);
}

#[tokio::test]
async fn configured_minimum_is_raised_to_the_floor_of_8() {
    let valkey = live_valkey().await;
    let store = live_sql(&valkey.store).await;

    let err = ensure_admin(&store, &FakePasswordReader::password("1234567"), "Eve", 0)
        .await
        .expect_err("7 chars below the floor");
    assert_eq!(
        err,
        AdminError::Usage("password must be at least 8 characters".to_owned())
    );

    let outcome = ensure_admin(&store, &FakePasswordReader::password("12345678"), "Eve", 0)
        .await
        .expect("8 chars meets the floor");
    assert_eq!(outcome, AdminOutcome::Created);
}

#[tokio::test]
async fn invalid_username_is_usage_error_before_any_prompt() {
    let valkey = live_valkey().await;
    let store = live_sql(&valkey.store).await;
    let never = FakePasswordReader::failure(AdminError::Store("must not be called".to_owned()));

    for bad in ["", "ab", "bad name!", "a".repeat(33).as_str()] {
        let err = ensure_admin(&store, &never, bad, MIN_LEN)
            .await
            .expect_err("bad username must fail");
        assert_eq!(err.exit_code(), 2, "input: {bad:?}");
    }
    assert_eq!(audit_entries(&store).await, [] as [std::string::String; 0]);
}

#[tokio::test]
async fn prompt_failure_maps_to_its_exit_code() {
    let valkey = live_valkey().await;
    let store = live_sql(&valkey.store).await;

    // Mismatched double prompt is a usage error; nothing is stored.
    let mismatch =
        FakePasswordReader::failure(AdminError::Usage("passwords do not match".to_owned()));
    let err = ensure_admin(&store, &mismatch, "Dave", MIN_LEN)
        .await
        .expect_err("mismatch must fail");
    assert_eq!(err.exit_code(), 2);
    assert_eq!(store.find_by_name("Dave").await.unwrap(), None);

    // Unreadable input is a store error.
    let unreadable = FakePasswordReader::failure(AdminError::Store("stdin gone".to_owned()));
    let err = ensure_admin(&store, &unreadable, "Dave", MIN_LEN)
        .await
        .expect_err("unreadable input must fail");
    assert_eq!(err.exit_code(), 1);
    assert_eq!(audit_entries(&store).await, [] as [std::string::String; 0]);
}

#[tokio::test]
async fn audit_entry_carries_actor_action_target_time() {
    let (actor, action, target, time) =
        audit_fields(&audit_entry("admin.create", "erin", 1_700_000_000));
    assert_eq!(
        (actor.as_str(), action.as_str(), target.as_str(), time),
        (AUDIT_ACTOR_CLI, "admin.create", "erin", 1_700_000_000)
    );
}

fn bin() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_bakawatch"));
    // Cleared so ambient proxy vars cannot leak into the child; every needed
    // variable is set explicitly per test.
    cmd.env_clear();
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    cmd
}

#[tokio::test]
async fn admin_create_rejects_bad_username_without_valkey() {
    // Usage is checked before config: no VALKEY_URL is needed for exit 2.
    let out = bin()
        .arg("admin")
        .arg("create")
        .arg("bad name!")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2), "{}", text(&out));
}

#[tokio::test]
async fn admin_create_without_valkey_url_is_exit_1() {
    // Run outside the project root: the binary loads a `.env` from its working
    // directory, and the project's dev `.env` sets VALKEY_URL.
    let out = bin()
        .current_dir(std::env::temp_dir())
        .arg("admin")
        .arg("create")
        .arg("alice")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", text(&out));
    assert!(text(&out).contains("VALKEY_URL"), "{}", text(&out));
}

/// Live-Valkey binary test: `admin create` (piped stdin password), then the
/// promote path, verified through [`AdminStore`] reads. Ignored by default;
/// run with `VALKEY_TEST_URL` set (see the module docs).
#[tokio::test]
async fn live_valkey_admin_create_binary() {
    use bakawatch_store::AuditLog as _;
    use bakawatch_store::cli_admin::AdminStore as _;

    fn run_create(url: &str, db_url: &str, username: &str, password: &str) -> std::process::Output {
        let mut child = bin();
        child
            .env("VALKEY_URL", url)
            .env("DATABASE_URL", db_url)
            // The result line is asserted on stdout; keep INFO logs out of it.
            .env("BAKAWATCH_LOG", "error")
            .arg("admin")
            .arg("create")
            .arg(username)
            .stdin(Stdio::piped());
        let mut child = child.spawn().expect("spawn bakawatch");
        child
            .stdin
            .as_mut()
            .expect("piped stdin")
            .write_all(format!("{password}\n").as_bytes())
            .expect("write password to stdin");
        child.wait_with_output().expect("wait for bakawatch")
    }

    let url = bakawatch_store::test_helpers::valkey_test_url();
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_nanos()
        % 10_000_000_000;
    let username = format!("a06u{stamp:010}");
    let password = "live-admin-pw-123";
    // The binary writes accounts and audit entries to SQL (like
    // production); Valkey is only the session/throttle backend. The temp
    // database is dropped with the dir, so no cleanup is needed.
    let dir = tempfile::tempdir().expect("tempdir");
    let db_url = format!(
        "sqlite://{}?mode=rwc",
        dir.path().join("admin-cli.db").display()
    );

    // Fresh account: created as admin, one stdout line, no password leak.
    let out = run_create(&url, &db_url, &username, password);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(
        stdout.trim(),
        format!("admin {username}: created as admin"),
        "one result line"
    );
    assert!(!text(&out).contains(password), "password never printed");

    let meta = bakawatch_store::test_helpers::connect_sql_only(&db_url)
        .await
        .expect("connect to SQL metadata");
    let row = meta.find_by_name(&username).await.unwrap().unwrap();
    assert_eq!(row.site_role, "admin");
    assert!(verify_password(password, &row.password_hash));
    let entries = meta.list_audit(0, 10).await.expect("list audit");
    assert_eq!(entries.len(), 1);
    let (actor, action, target, _) = audit_fields(&entries[0]);
    assert_eq!(
        (actor.as_str(), action.as_str(), target.as_str()),
        (AUDIT_ACTOR_CLI, "admin.create", username.as_str())
    );

    // Existing account: promoted, password kept.
    let out = run_create(&url, &db_url, &username, "some-other-password-1");
    assert_eq!(out.status.code(), Some(0), "{}", text(&out));
    assert!(
        String::from_utf8_lossy(&out.stdout)
            .trim()
            .ends_with("promoted to admin"),
        "{}",
        text(&out)
    );
    let row = meta.find_by_name(&username).await.unwrap().unwrap();
    assert!(verify_password(password, &row.password_hash));
    let entries = meta.list_audit(0, 10).await.expect("list audit");
    assert_eq!(entries.len(), 2);
    let (_, action, _, _) = audit_fields(&entries[1]);
    assert_eq!(action, "admin.promote");
}

/// Audit entries, newest first, as the admin API reads them.
async fn audit_entries(store: &SqlStore) -> Vec<String> {
    bakawatch_store::AuditLog::list_audit(store, 0, 1000)
        .await
        .expect("list audit")
}
