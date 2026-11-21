//! Admission tests: pure matrix (no Valkey) plus one ignored live race test.

use clap::Parser;

use super::*;
use crate::config::Cli;
use crate::realtime::slugs;
use crate::realtime::state::OwnerKind;
use crate::storage::valkey::Store;

fn test_config(allow_anonymous: bool) -> ServeConfig {
    let mut argv = vec!["bakasync", "--valkey-url", "redis://valkey:6379"];
    if !allow_anonymous {
        argv.push("--allow-anonymous=false");
    }
    let cli = Cli::try_parse_from(argv).expect("test config args");
    cli.serve
}

fn anon() -> Caller {
    Caller::Anonymous {
        user_id: "anon-1".to_owned(),
        user_secret: "secret-1".to_owned(),
    }
}

fn account() -> Caller {
    Caller::Account {
        user_id: "user-1".to_owned(),
        site_role: SiteRole::User,
    }
}

/// Full matrix: caller × exists × allow_anonymous × requested.
#[test]
fn admission_matrix() {
    let allowed = test_config(true);
    let forbidden = test_config(false);
    // (caller_is_anon, room_exists, allow_anonymous, requested, expected)
    let cases: &[(&str, bool, bool, Option<&str>, &str)] = &[
        // Existing rooms: always join, whoever asks.
        ("anon", true, true, None, "join"),
        ("anon", true, true, Some("room-x"), "join"),
        ("anon", true, false, None, "join"),
        ("anon", true, false, Some("room-x"), "join"),
        ("acct", true, true, None, "join"),
        ("acct", true, true, Some("room-x"), "join"),
        ("acct", true, false, None, "join"),
        ("acct", true, false, Some("room-x"), "join"),
        // Anonymous creation, allowed: random only.
        ("anon", false, true, None, "create-random"),
        ("anon", false, true, Some("  "), "create-random"),
        ("anon", false, true, Some("my-room"), "reject-custom-login"),
        // Anonymous creation, forbidden: never create.
        ("anon", false, false, None, "reject-forbidden"),
        ("anon", false, false, Some("my-room"), "reject-forbidden"),
        // Account creation: random or custom, either flag.
        ("acct", false, true, None, "create-random"),
        ("acct", false, false, None, "create-random"),
        (
            "acct",
            false,
            true,
            Some("My-Room_7"),
            "create-custom:my-room_7",
        ),
        (
            "acct",
            false,
            false,
            Some("my-room"),
            "create-custom:my-room",
        ),
        // Account custom slugs: bad format and reserved are rejected.
        ("acct", false, true, Some("has space"), "reject-invalid"),
        ("acct", false, true, Some("api"), "reject-invalid"),
        ("acct", false, true, Some("a/b"), "reject-invalid"),
        ("acct", false, false, Some("ADMIN"), "reject-invalid"),
    ];
    for (who, exists, allow, requested, expected) in cases {
        let caller = if *who == "anon" { anon() } else { account() };
        let config = if *allow { &allowed } else { &forbidden };
        let got = decide(&caller, *requested, *exists, config);
        let tag = match &got {
            Admission::Join => "join".to_owned(),
            Admission::Create { slug_mode } => match slug_mode {
                SlugMode::Random => "create-random".to_owned(),
                SlugMode::Custom(slug) => format!("create-custom:{slug}"),
            },
            Admission::Reject(reason) => match reason {
                RejectReason::CreateForbidden => "reject-forbidden".to_owned(),
                RejectReason::SlugInvalid => "reject-invalid".to_owned(),
                RejectReason::CustomSlugRequiresLogin => "reject-custom-login".to_owned(),
                RejectReason::SlugTaken | RejectReason::Unknown => "reject-other".to_owned(),
            },
        };
        assert_eq!(
            &tag, expected,
            "who={who} exists={exists} allow={allow} req={requested:?}"
        );
    }
}

/// A join for a specific missing room by an anonymous caller reports a
/// reject, it never creates or joins — under either `ALLOW_ANONYMOUS`
/// setting. (A blank request with creation allowed is the random-create
/// landing flow, not a join.)
#[test]
fn join_missing_room_by_anonymous_never_creates() {
    for allow in [true, false] {
        let config = test_config(allow);
        let got = decide(&anon(), Some("ghost-room"), false, &config);
        assert!(
            matches!(got, Admission::Reject(_)),
            "allow={allow}: must reject, got {got:?}"
        );
        assert!(
            !matches!(got, Admission::Create { .. } | Admission::Join),
            "allow={allow}: must not create or join"
        );
    }
    // The two anonymous rejects carry their documented wire codes.
    assert_eq!(
        decide(&anon(), Some("ghost-room"), false, &test_config(true)),
        Admission::Reject(RejectReason::CustomSlugRequiresLogin)
    );
    assert_eq!(
        decide(&anon(), Some("ghost-room"), false, &test_config(false)),
        Admission::Reject(RejectReason::CreateForbidden)
    );
}

/// Wire codes for `room:join:rejected`, including the new §2.8 reason.
#[test]
fn reject_wire_codes() {
    assert_eq!(RejectReason::CreateForbidden.reason(), "create_forbidden");
    assert_eq!(RejectReason::SlugInvalid.reason(), "slug_invalid");
    assert_eq!(RejectReason::SlugTaken.reason(), "slug_taken");
    assert_eq!(
        RejectReason::CustomSlugRequiresLogin.reason(),
        "custom_slug_requires_login"
    );
    assert_eq!(RejectReason::Unknown.reason(), "unknown");
    assert_eq!(
        AdmissionError::Rejected(RejectReason::SlugTaken).reason(),
        "slug_taken"
    );
}

/// Caller identity feeds room ownership (§2.4).
#[test]
fn caller_owner_mapping() {
    assert_eq!(anon().user_id(), "anon-1");
    assert_eq!(anon().owner_kind(), OwnerKind::Anonymous);
    assert_eq!(account().user_id(), "user-1");
    assert_eq!(account().owner_kind(), OwnerKind::User);
}

fn live_url() -> String {
    std::env::var("VALKEY_TEST_URL")
        .expect("VALKEY_TEST_URL must be set (e.g. redis://127.0.0.1:PORT)")
}

fn unique_slug(prefix: &str) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    format!("{prefix}-{}-{}", std::process::id(), nanos % 1_000_000_000)
}

/// Live-Valkey race: N concurrent `create_room` calls for one custom slug
/// yield exactly one creator; losers join the winner's room. Ignored by
/// default; run with a real Valkey, e.g.:
/// `VALKEY_TEST_URL=redis://127.0.0.1:PORT cargo test -- --ignored`
#[ignore = "needs live Valkey: set VALKEY_TEST_URL and run with -- --ignored"]
#[tokio::test]
async fn live_valkey_create_room_custom_slug_race() {
    let store = Store::connect(&live_url()).await.expect("connect");
    let config = test_config(true);
    let slug = unique_slug("admit-race");
    let caller = account();

    let mut tasks = Vec::new();
    for _ in 0..16 {
        let (store, caller, config, slug) =
            (store.clone(), caller.clone(), config.clone(), slug.clone());
        tasks.push(tokio::spawn(async move {
            create_room(&store, &caller, Some(&slug), &config).await
        }));
    }
    let mut created = 0;
    for task in tasks {
        let room = task.await.expect("join").expect("create_room");
        assert_eq!(room.slug, slug);
        assert_eq!(room.state.owner_id, "user-1");
        assert_eq!(room.state.owner_kind, OwnerKind::User);
        assert!(!room.state.id.is_empty(), "internal id assigned");
        if room.created {
            created += 1;
        }
    }
    assert_eq!(created, 1, "exactly one concurrent create must win");

    // Random creation lands a valid slug owned by the anonymous caller.
    let random = create_room(&store, &anon(), None, &config)
        .await
        .expect("random create");
    assert!(random.created);
    assert!(slugs::is_valid_slug(&random.slug));
    assert_eq!(random.state.owner_id, "anon-1");
    assert_eq!(random.state.owner_kind, OwnerKind::Anonymous);

    // Cleanup by id (SYNC-186: Valkey keys are id-keyed).
    for slug in [&slug, &random.slug] {
        if let Some(state) = store.get_room_state(slug).await.expect("get") {
            let _ = store
                .del(&crate::storage::valkey::keys::room_state(&state.id))
                .await;
        }
    }
}
