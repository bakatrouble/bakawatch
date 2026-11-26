//! Admission tests: pure matrix (no Valkey) plus one live-Valkey race test.

use bakawatch_realtime::config::WsConfig;
use bakawatch_realtime::room::lifecycle::admission::*;
use bakawatch_realtime::room::lifecycle::slugs;
use bakawatch_schema::room::OwnerKind;
use bakawatch_schema::room::caller::{Caller, SiteRole};
use bakawatch_store::test_helpers::live_store;

fn test_config(allow_anonymous: bool) -> WsConfig {
    let mut config = WsConfig::test_config();
    config.allow_anonymous = allow_anonymous;
    config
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

/// Full creation matrix: caller × allow_anonymous × requested.
#[test]
fn admission_matrix() {
    let allowed = test_config(true);
    let forbidden = test_config(false);
    // (anonymous_caller, allow_anonymous, requested, expected)
    let cases: &[(bool, bool, Option<&str>, &str)] = &[
        // Anonymous creation, allowed: random only.
        (true, true, None, "create-random"),
        (true, true, Some("  "), "create-random"),
        (true, true, Some("my-room"), "reject-custom-login"),
        // Anonymous creation, forbidden: never create.
        (true, false, None, "reject-forbidden"),
        (true, false, Some("my-room"), "reject-forbidden"),
        // Account creation: random or custom, either flag.
        (false, true, None, "create-random"),
        (false, false, None, "create-random"),
        (false, true, Some("My-Room_7"), "create-custom:my-room_7"),
        (false, false, Some("my-room"), "create-custom:my-room"),
        // Account custom slugs: bad format and reserved are rejected.
        (false, true, Some("has space"), "reject-invalid"),
        (false, true, Some("api"), "reject-invalid"),
        (false, true, Some("a/b"), "reject-invalid"),
        (false, false, Some("ADMIN"), "reject-invalid"),
    ];
    for (is_anon, allow, requested, expected) in cases {
        let caller = if *is_anon { anon() } else { account() };
        let config = if *allow { &allowed } else { &forbidden };
        let got = decide(&caller, *requested, config);
        let tag = match &got {
            Ok(SlugMode::Random) => "create-random".to_owned(),
            Ok(SlugMode::Custom(slug)) => format!("create-custom:{slug}"),
            Err(RejectReason::CreateForbidden) => "reject-forbidden".to_owned(),
            Err(RejectReason::SlugInvalid) => "reject-invalid".to_owned(),
            Err(RejectReason::CustomSlugRequiresLogin) => "reject-custom-login".to_owned(),
            Err(RejectReason::SlugTaken) => "reject-taken".to_owned(),
        };
        assert_eq!(
            &tag, expected,
            "anon={is_anon} allow={allow} req={requested:?}"
        );
    }
}

/// Wire codes for the creation refusals, including the custom-slug reason.
#[test]
fn reject_wire_codes() {
    assert_eq!(RejectReason::CreateForbidden.reason(), "create_forbidden");
    assert_eq!(RejectReason::SlugInvalid.reason(), "slug_invalid");
    assert_eq!(RejectReason::SlugTaken.reason(), "slug_taken");
    assert_eq!(
        RejectReason::CustomSlugRequiresLogin.reason(),
        "custom_slug_requires_login"
    );
}

/// The anonymous caller needs both members, non-empty.
#[test]
fn anonymous_caller_needs_both_members() {
    assert_eq!(
        anonymous_caller(Some("anon-1"), Some("secret-1")),
        Some(anon())
    );
    assert_eq!(anonymous_caller(Some("  "), Some("secret-1")), None);
    assert_eq!(anonymous_caller(Some("anon-1"), Some("")), None);
    assert_eq!(anonymous_caller(None, Some("secret-1")), None);
    assert_eq!(anonymous_caller(Some("anon-1"), None), None);
}

/// Caller identity feeds room ownership.
#[test]
fn caller_owner_mapping() {
    assert_eq!(anon().user_id(), "anon-1");
    assert_eq!(anon().owner_kind(), OwnerKind::Anonymous);
    assert_eq!(account().user_id(), "user-1");
    assert_eq!(account().owner_kind(), OwnerKind::User);
}

fn unique_slug(prefix: &str) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    format!("{prefix}-{}-{}", std::process::id(), nanos % 1_000_000_000)
}

/// Live-Valkey race: N concurrent `create_room` calls for one custom slug
/// yield exactly one winner; every loser is refused as `slug_taken`. The
/// winner's record is the one that stays.
#[tokio::test]
async fn live_valkey_create_room_custom_slug_race() {
    let store = live_store().await;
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
        match task.await.expect("join") {
            Ok(claimed) => {
                assert_eq!(claimed, slug);
                created += 1;
            }
            Err(error) => assert_eq!(error.to_string(), "room request rejected: slug_taken"),
        }
    }
    assert_eq!(created, 1, "exactly one concurrent create must win");

    let state = store
        .live
        .get_state(&slug)
        .await
        .expect("read")
        .expect("winner's record");
    assert_eq!(state.owner_id, "user-1");
    assert_eq!(state.owner_kind, OwnerKind::User);
    assert_eq!(state.room_id, slug);

    // Random creation lands a valid slug owned by the anonymous caller.
    let random = create_room(&store, &anon(), None, &config)
        .await
        .expect("random create");
    assert!(bakawatch_store::slugs::is_valid_slug(&random));
    let random_state = store
        .live
        .get_state(&random)
        .await
        .expect("read")
        .expect("random record");
    assert_eq!(random_state.owner_id, "anon-1");
    assert_eq!(random_state.owner_kind, OwnerKind::Anonymous);

    slugs::release_slug(&store, &slug).await.expect("cleanup");
    slugs::release_slug(&store, &random)
        .await
        .expect("cleanup random");
}
