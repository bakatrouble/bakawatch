//! admin CLI tests: decision logic on fakes (fast) plus one ignored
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
    clippy::unimplemented,
    reason = "test code: panics and dbg output are the failure report"
)]
// Test-only crate: tests fail loudly on bugs instead of threading typed
// errors everywhere (see `Cargo.toml [lints]`).

use std::io::Write as _;
use std::process::{Command, Stdio};

use bakawatch_auth::admin::create::{
    AUDIT_ACTOR_CLI, AdminError, AdminOutcome, audit_entry, ensure_admin,
};
use bakawatch_auth::local::{hash_password, verify_password};
use bakawatch_schema::audit::AuditAction;
use bakawatch_schema::instant::from_unix_millis;
use bakawatch_store::Store;
use bakawatch_store::repos::audit::AuditEntry;
use bakawatch_store::test_helpers::live_store;

/// Canned [`PasswordReader`](bakawatch_auth::admin::create::PasswordReader) for tests.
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

impl bakawatch_auth::admin::create::PasswordReader for FakePasswordReader {
    fn read_password(&self) -> Result<String, AdminError> {
        self.0.clone()
    }
}

/// Seed an account row (stands in for local login registration). Returns the uid.
async fn seed(store: &Store, username: &str, password_hash: &str, role: &str) -> String {
    use bakawatch_store::repos::accounts::RegisterOutcome;
    let uid = match store
        .accounts
        .create_account(username, password_hash)
        .await
        .unwrap()
    {
        RegisterOutcome::Created { uid } => uid,
        RegisterOutcome::NameTaken => panic!("fresh name taken"),
    };
    store
        .admin
        .set_site_role(
            &uid,
            if role == "admin" {
                bakawatch_schema::room::SiteRole::Admin
            } else {
                bakawatch_schema::room::SiteRole::User
            },
        )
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

/// One audit entry as (actor, action text, target, instant).
fn audit_fields(entry: &AuditEntry) -> (String, String, String, time::OffsetDateTime) {
    (
        entry.actor.clone(),
        entry.action.as_str().to_owned(),
        entry.target.clone(),
        entry.occurred_at,
    )
}

#[tokio::test]
async fn existing_account_is_promoted_and_keeps_password() {
    let store = live_store().await;
    let old_hash = hash_password("old-password-xyz").unwrap();
    seed(&store, "Alice", &old_hash, "user").await;
    // The reader must not be touched on the promote path.
    let never = FakePasswordReader::failure(AdminError::Store("must not be called".to_owned()));

    let outcome = ensure_admin(&store, &never, "ALICE", MIN_LEN)
        .await
        .expect("promote succeeds");
    assert_eq!(outcome, AdminOutcome::Promoted);

    let row = store.admin.find_by_name("alice").await.unwrap().unwrap();
    assert_eq!(row.site_role, bakawatch_schema::room::SiteRole::Admin);
    let hash = store.admin.password_hash(&row.uid).await.unwrap().unwrap();
    assert!(verify_password("old-password-xyz", &hash));
    assert_eq!(hash, old_hash, "hash untouched");

    let audit = audit_entries(&store).await;
    assert_eq!(audit.len(), 1);
    let (actor, action, target, time) = audit_fields(&audit[0]);
    assert_eq!(
        (actor.as_str(), action.as_str(), target.as_str()),
        (AUDIT_ACTOR_CLI, "admin.promote", "ALICE")
    );
    assert!(time > time::OffsetDateTime::UNIX_EPOCH);
}

#[tokio::test]
async fn missing_account_is_created_as_admin() {
    let store = live_store().await;
    let reader = FakePasswordReader::password("a-brand-new-password-1");

    let outcome = ensure_admin(&store, &reader, "Bob", MIN_LEN)
        .await
        .expect("create succeeds");
    assert_eq!(outcome, AdminOutcome::Created);

    let row = store.admin.find_by_name("bOB").await.unwrap().unwrap();
    assert_eq!(row.username, "Bob", "case preserved for display");
    assert_eq!(row.site_role, bakawatch_schema::room::SiteRole::Admin);
    let hash = store.admin.password_hash(&row.uid).await.unwrap().unwrap();
    assert!(verify_password("a-brand-new-password-1", &hash));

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
    let store = live_store().await;
    let reader = FakePasswordReader::password("short");

    let err = ensure_admin(&store, &reader, "Carol", MIN_LEN)
        .await
        .expect_err("short password must fail");
    assert_eq!(err.exit_code(), 2);
    assert!(err.message().contains("at least 12"), "{}", err.message());
    assert_eq!(store.admin.find_by_name("Carol").await.unwrap(), None);
    assert!(audit_entries(&store).await.is_empty());
}

#[tokio::test]
async fn configured_minimum_is_raised_to_the_floor_of_8() {
    let store = live_store().await;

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
    let store = live_store().await;
    let never = FakePasswordReader::failure(AdminError::Store("must not be called".to_owned()));

    for bad in ["", "ab", "bad name!", "a".repeat(33).as_str()] {
        let err = ensure_admin(&store, &never, bad, MIN_LEN)
            .await
            .expect_err("bad username must fail");
        assert_eq!(err.exit_code(), 2, "input: {bad:?}");
    }
    assert!(audit_entries(&store).await.is_empty());
}

#[tokio::test]
async fn prompt_failure_maps_to_its_exit_code() {
    let store = live_store().await;

    // Mismatched double prompt is a usage error; nothing is stored.
    let mismatch =
        FakePasswordReader::failure(AdminError::Usage("passwords do not match".to_owned()));
    let err = ensure_admin(&store, &mismatch, "Dave", MIN_LEN)
        .await
        .expect_err("mismatch must fail");
    assert_eq!(err.exit_code(), 2);
    assert_eq!(store.admin.find_by_name("Dave").await.unwrap(), None);

    // Unreadable input is a store error.
    let unreadable = FakePasswordReader::failure(AdminError::Store("stdin gone".to_owned()));
    let err = ensure_admin(&store, &unreadable, "Dave", MIN_LEN)
        .await
        .expect_err("unreadable input must fail");
    assert_eq!(err.exit_code(), 1);
    assert!(audit_entries(&store).await.is_empty());
}

#[tokio::test]
async fn audit_entry_carries_actor_action_target_time() {
    let (actor, action, target, time) = audit_fields(&audit_entry(
        AuditAction::Create,
        "erin",
        from_unix_millis(1_700_000_000_000),
    ));
    assert_eq!(
        (actor.as_str(), action.as_str(), target.as_str(), time),
        (
            AUDIT_ACTOR_CLI,
            "admin.create",
            "erin",
            from_unix_millis(1_700_000_000_000)
        )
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
    // Usage is checked before config: no store settings are needed for
    // exit 2.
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
    // Run outside the project root with a cleared environment: no layer sets
    // `STORE__VALKEY_URL`, so validation refuses before the store is used.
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
/// promote path, verified through the admin repo reads. Ignored by default;
/// run with `VALKEY_TEST_URL` set (see the module docs).
#[tokio::test]
async fn live_valkey_admin_create_binary() {
    fn run_create(url: &str, db_url: &str, username: &str, password: &str) -> std::process::Output {
        let mut child = bin();
        child
            .env("STORE__VALKEY_URL", url)
            .env("STORE__DATABASE_URL", db_url)
            // The result line is asserted on stdout; keep INFO logs out of it.
            .env("TELEMETRY__LOG_FILTER", "error")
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

    let meta = Store::connect(
        &url,
        std::time::Duration::from_millis(
            bakawatch_store::test_helpers::default_test_op_timeout_ms(),
        ),
        &db_url,
    )
    .await
    .expect("connect to SQL metadata");
    let row = meta.admin.find_by_name(&username).await.unwrap().unwrap();
    assert_eq!(row.site_role, bakawatch_schema::room::SiteRole::Admin);
    let hash = meta.admin.password_hash(&row.uid).await.unwrap().unwrap();
    assert!(verify_password(password, &hash));
    let entries = meta.admin.list_audit(0, 10).await.expect("list audit");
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
    let row = meta.admin.find_by_name(&username).await.unwrap().unwrap();
    let hash = meta.admin.password_hash(&row.uid).await.unwrap().unwrap();
    assert!(verify_password(password, &hash));
    let entries = meta.admin.list_audit(0, 10).await.expect("list audit");
    assert_eq!(entries.len(), 2);
    let (_, action, _, _) = audit_fields(&entries[1]);
    assert_eq!(action, "admin.promote");
}

/// Audit entries, newest first, as the admin API reads them.
async fn audit_entries(store: &Store) -> Vec<AuditEntry> {
    store.admin.list_audit(0, 1000).await.expect("list audit")
}
