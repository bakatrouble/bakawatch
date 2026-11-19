//! A06 admin CLI tests: decision logic on fakes (fast) plus one ignored
//! live-Valkey test that runs the real binary.
//!
//! The live test needs Valkey:
//! `VALKEY_TEST_URL=redis://127.0.0.1:<free port> cargo test --test admin_cli -- --ignored`
//! (start Valkey with
//! `docker run -d --rm -p 127.0.0.1:<free port>:6379 valkey/valkey:9.1-alpine`,
//! then `docker stop <id>`).

use std::io::Write as _;
use std::process::{Command, Stdio};

mod support;

use bakasync::auth::local::{hash_password, verify_password};
use bakasync::cli::admin::{
    AUDIT_ACTOR_CLI, AdminError, AdminOutcome, AdminStore as _, audit_entry, ensure_admin,
};
use bakasync::routes::admin_store::AdminBackend;
use support::kevy_store::KevyStore;

/// Canned [`PasswordReader`](bakasync::cli::admin::PasswordReader) for tests.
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

impl bakasync::cli::admin::PasswordReader for FakePasswordReader {
    fn read_password(&self) -> Result<String, AdminError> {
        self.0.clone()
    }
}

/// Seed an account row (stands in for A01 registration). Returns the uid.
async fn seed(store: &KevyStore, username: &str, password_hash: &str, role: &str) -> String {
    use bakasync::auth::accounts::{RegisterOutcome, register_account};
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
    let store = KevyStore::default();
    let old_hash = hash_password("old-password-xyz");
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

    let audit = store.audit_entries();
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
    let store = KevyStore::default();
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

    let audit = store.audit_entries();
    assert_eq!(audit.len(), 1);
    let (actor, action, target, _) = audit_fields(&audit[0]);
    assert_eq!(
        (actor.as_str(), action.as_str(), target.as_str()),
        (AUDIT_ACTOR_CLI, "admin.create", "Bob")
    );
}

#[tokio::test]
async fn short_password_is_rejected_and_stores_nothing() {
    let store = KevyStore::default();
    let reader = FakePasswordReader::password("short");

    let err = ensure_admin(&store, &reader, "Carol", MIN_LEN)
        .await
        .expect_err("short password must fail");
    assert_eq!(err.exit_code(), 2);
    assert!(err.message().contains("at least 12"), "{}", err.message());
    assert_eq!(store.find_by_name("Carol").await.unwrap(), None);
    assert!(store.audit_entries().is_empty());
}

#[tokio::test]
async fn configured_minimum_is_raised_to_the_floor_of_8() {
    let store = KevyStore::default();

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
    let store = KevyStore::default();
    let never = FakePasswordReader::failure(AdminError::Store("must not be called".to_owned()));

    for bad in ["", "ab", "bad name!", "a".repeat(33).as_str()] {
        let err = ensure_admin(&store, &never, bad, MIN_LEN)
            .await
            .expect_err("bad username must fail");
        assert_eq!(err.exit_code(), 2, "input: {bad:?}");
    }
    assert!(store.audit_entries().is_empty());
}

#[tokio::test]
async fn prompt_failure_maps_to_its_exit_code() {
    let store = KevyStore::default();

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
    assert!(store.audit_entries().is_empty());
}

#[test]
fn audit_entry_carries_actor_action_target_time() {
    let (actor, action, target, time) =
        audit_fields(&audit_entry("admin.create", "erin", 1_700_000_000));
    assert_eq!(
        (actor.as_str(), action.as_str(), target.as_str(), time),
        (AUDIT_ACTOR_CLI, "admin.create", "erin", 1_700_000_000)
    );
}

fn bin() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_bakasync"));
    // Cleared so ambient proxy vars cannot leak into the child; every needed
    // variable is set explicitly per test.
    cmd.env_clear();
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    cmd
}

#[test]
fn admin_create_rejects_bad_username_without_valkey() {
    // Usage is checked before config: no VALKEY_URL is needed for exit 2.
    let out = bin()
        .arg("admin")
        .arg("create")
        .arg("bad name!")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2), "{}", text(&out));
}

#[test]
fn admin_create_without_valkey_url_is_exit_1() {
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
#[ignore = "needs live Valkey: set VALKEY_TEST_URL (docker run valkey/valkey:9.1-alpine)"]
#[tokio::test]
async fn live_valkey_admin_create_binary() {
    use bakasync::cli::admin::AdminStore as _;

    let url = std::env::var("VALKEY_TEST_URL").expect("VALKEY_TEST_URL must be set");
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_nanos()
        % 10_000_000_000;
    let username = format!("a06u{stamp:010}");
    let password = "live-admin-pw-123";
    let store = bakasync::storage::valkey::Store::connect(&url)
        .await
        .expect("connect to Valkey");

    async fn audit_len(store: &bakasync::storage::valkey::Store) -> i64 {
        store
            .eval(
                "return redis.call(\"LLEN\", KEYS[1])",
                &[bakasync::storage::valkey::keys::audit_admin()],
                &[],
            )
            .await
            .unwrap()
    }
    async fn audit_tail(store: &bakasync::storage::valkey::Store, from: i64) -> Vec<String> {
        let from_str = from.to_string();
        store
            .eval(
                "return redis.call(\"LRANGE\", KEYS[1], ARGV[1], -1)",
                &[bakasync::storage::valkey::keys::audit_admin()],
                &[from_str.as_str()],
            )
            .await
            .unwrap()
    }

    fn run_create(url: &str, username: &str, password: &str) -> std::process::Output {
        let mut child = bin();
        child
            .env("VALKEY_URL", url)
            .arg("admin")
            .arg("create")
            .arg(username)
            .stdin(Stdio::piped());
        let mut child = child.spawn().expect("spawn bakasync");
        child
            .stdin
            .as_mut()
            .expect("piped stdin")
            .write_all(format!("{password}\n").as_bytes())
            .expect("write password to stdin");
        child.wait_with_output().expect("wait for bakasync")
    }

    let before = audit_len(&store).await;

    // Fresh account: created as admin, one stdout line, no password leak.
    let out = run_create(&url, &username, password);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(
        stdout.trim(),
        format!("admin {username}: created as admin"),
        "one result line"
    );
    assert!(!text(&out).contains(password), "password never printed");

    let row = store.find_by_name(&username).await.unwrap().unwrap();
    assert_eq!(row.site_role, "admin");
    assert!(verify_password(password, &row.password_hash));
    let tail = audit_tail(&store, before).await;
    assert_eq!(tail.len(), 1);
    let (actor, action, target, _) = audit_fields(&tail[0]);
    assert_eq!(
        (actor.as_str(), action.as_str(), target.as_str()),
        (AUDIT_ACTOR_CLI, "admin.create", username.as_str())
    );

    // Existing account: promoted, password kept.
    let out = run_create(&url, &username, "some-other-password-1");
    assert_eq!(out.status.code(), Some(0), "{}", text(&out));
    assert!(
        String::from_utf8_lossy(&out.stdout)
            .trim()
            .ends_with("promoted to admin"),
        "{}",
        text(&out)
    );
    let row = store.find_by_name(&username).await.unwrap().unwrap();
    assert!(verify_password(password, &row.password_hash));
    let tail = audit_tail(&store, before).await;
    assert_eq!(tail.len(), 2);
    let (_, action, _, _) = audit_fields(&tail[1]);
    assert_eq!(action, "admin.promote");

    // Cleanup: account keys only (`audit:admin` is an append-only log).
    let uid = row.uid.clone();
    store
        .del(&bakasync::storage::valkey::keys::user_name(&username))
        .await
        .unwrap();
    store
        .del(&bakasync::storage::valkey::keys::user(&uid))
        .await
        .unwrap();
    store
        .del(&bakasync::storage::valkey::keys::user_identities(&uid))
        .await
        .unwrap();
}
