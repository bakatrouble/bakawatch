use bakawatch_api::routes::rooms::settings_patch::*;
use bakawatch_realtime::room::settings::SettingsRefusal as SettingsError;
use bakawatch_realtime::room::settings::validate::{
    ValidatedPatch, apply_patch_with, authorize_and_validate, hash_join_change,
};
use bakawatch_schema::http::RoomSettingsPatch;
use bakawatch_schema::room::caller::{Caller, SiteRole};
use bakawatch_schema::room::create_room_state;
use bakawatch_schema::room::rules::display_name::set_display_name;
use bakawatch_schema::room::rules::security::{set_default_role, set_youtube_iframe};
use bakawatch_schema::room::rules::state::add_participant;
use bakawatch_schema::room::rules::state::now_ms;
use bakawatch_schema::room::{OwnerKind, Participant, Role, RoomState};

fn owner_actor() -> Caller {
    Caller::Account {
        user_id: "owner-1".to_owned(),
        site_role: SiteRole::User,
    }
}

fn sample_state() -> RoomState {
    let mut state = create_room_state("room-1", "owner-1", OwnerKind::User, 100);
    add_participant(
        &mut state,
        "owner-1",
        Participant::new(
            Role::Owner,
            bakawatch_schema::instant::from_unix_millis(100),
        ),
        100,
    );
    add_participant(
        &mut state,
        "mod-1",
        Participant::new(
            Role::Moderator,
            bakawatch_schema::instant::from_unix_millis(100),
        ),
        100,
    );
    state
}

#[allow(
    clippy::needless_pass_by_value,
    reason = "tests build the body inline and hand it over."
)]
fn validate(
    saved: &RoomState,
    actor: &Caller,
    owner: bool,
    admin: bool,
    patch: RoomSettingsPatch,
) -> Result<ValidatedPatch, SettingsError> {
    authorize_and_validate(saved, actor, owner, admin, into_settings_patch(&patch))
}

fn patch(json: serde_json::Value) -> RoomSettingsPatch {
    serde_json::from_value(json).expect("patch parses")
}

fn account(user_id: &str, site_role: SiteRole) -> Caller {
    Caller::Account {
        user_id: user_id.to_owned(),
        site_role,
    }
}

#[test]
fn owner_may_change_everything() {
    let saved = sample_state();
    let validated = validate(
        &saved,
        &owner_actor(),
        true,
        false,
        patch(serde_json::json!({
            "joinPassword": "s3cret",
            "defaultRole": "moderator",
            "youtubeIframe": true,
            "displayName": "Lounge",
        })),
    )
    .expect("owner passes");
    assert_eq!(validated.join_password, Some(Some("s3cret".to_owned())));
    assert_eq!(validated.default_role, Some(Some(Role::Moderator)));
    assert_eq!(validated.youtube_iframe, Some(Some(true)));
    assert_eq!(validated.display_name, Some(Some("Lounge".to_owned())));
}

/// Every unauthorized combination the WS gate enforced: owners pass
/// everything, moderators only the display name, guests nothing, site
/// admins only the iframe, and anonymous owners everything but slug.
#[test]
fn auth_matrix_matches_the_ws_rules() {
    let saved = sample_state();
    let anon_saved = RoomState {
        owner_kind: OwnerKind::Anonymous,
        owner_id: "anon-1".to_owned(),
        ..sample_state()
    };
    let anon = Caller::Anonymous {
        user_id: "anon-1".to_owned(),
        user_secret: "s3cret".to_owned(),
    };
    let owner = owner_actor();
    let moderator = account("mod-1", SiteRole::User);
    let guest = account("guest-9", SiteRole::User);
    let admin = account("guest-9", SiteRole::Admin);
    // (caller, owner?, admin?, state, allowed fields). `slug`
    // additionally needs the signed-in account owner, so the anonymous
    // owner loses it.
    let all = [
        "joinPassword",
        "defaultRole",
        "youtubeIframe",
        "displayName",
        "slug",
        "sponsorBlock",
    ];
    let cases: &[(&Caller, bool, bool, &RoomState, &[&str])] = &[
        (&owner, true, false, &saved, &all),
        (&moderator, false, false, &saved, &["displayName"]),
        (&guest, false, false, &saved, &[]),
        (&admin, false, true, &saved, &["youtubeIframe"]),
        (
            &anon,
            true,
            false,
            &anon_saved,
            &[
                "joinPassword",
                "defaultRole",
                "youtubeIframe",
                "displayName",
                "sponsorBlock",
            ],
        ),
    ];
    let bodies = [
        ("joinPassword", serde_json::json!({ "joinPassword": "x" })),
        ("defaultRole", serde_json::json!({ "defaultRole": "guest" })),
        (
            "youtubeIframe",
            serde_json::json!({ "youtubeIframe": false }),
        ),
        (
            "displayName",
            serde_json::json!({ "displayName": "Lounge" }),
        ),
        ("slug", serde_json::json!({ "slug": "new-slug" })),
        (
            "sponsorBlock",
            serde_json::json!({ "sponsorBlock": { "enabled": false } }),
        ),
    ];
    for (actor, owner, admin, state, allowed) in cases {
        for (field, body) in &bodies {
            let result = validate(state, actor, *owner, *admin, patch(body.clone()));
            if allowed.contains(field) {
                assert!(result.is_ok(), "{} may set {field}", actor.user_id());
            } else {
                assert_eq!(
                    result,
                    Err(SettingsError::Unauthorized),
                    "{} refused {field}",
                    actor.user_id()
                );
            }
        }
    }
}

#[test]
fn bad_values_reject_before_any_write() {
    let saved = sample_state();
    for (body, error) in [
        (
            serde_json::json!({ "joinPassword": "" }),
            SettingsError::InvalidPayload,
        ),
        (
            serde_json::json!({ "defaultRole": "owner" }),
            SettingsError::InvalidPayload,
        ),
        (
            serde_json::json!({ "defaultRole": null }),
            SettingsError::InvalidPayload,
        ),
        (
            serde_json::json!({ "slug": "  " }),
            SettingsError::InvalidPayload,
        ),
        (
            serde_json::json!({ "slug": "has spaces" }),
            SettingsError::SlugInvalid,
        ),
    ] {
        assert_eq!(
            validate(&saved, &owner_actor(), true, false, patch(body.clone())),
            Err(error),
            "rejects {body}"
        );
    }
    // Display-name rules live in `apply_patch` on the state; they still
    // precede any persistence, and the rejected change stores nothing.
    let validated = validate(
        &saved,
        &owner_actor(),
        true,
        false,
        patch(serde_json::json!({ "displayName": "n".repeat(65) })),
    )
    .expect("name shape validates");
    let mut next = saved.clone();
    assert!(apply_patch_blocking(&mut next, &validated).is_err());
    assert_eq!(next, saved, "rejected change stores nothing");
    assert_eq!(
        validate(
            &saved,
            &owner_actor(),
            true,
            false,
            patch(serde_json::json!({ "slug": "  New-Slug  " }))
        )
        .expect("normalizes")
        .slug
        .as_deref(),
        Some("new-slug"),
        "slug normalizes like the room-creation path"
    );
}

/// Synchronous `apply_patch` for tests (password hashing is the only
/// async step, and the empty-password refusal precedes it).
fn apply_patch_blocking(
    state: &mut RoomState,
    patch: &ValidatedPatch,
) -> Result<(), SettingsError> {
    assert!(
        !(patch.join_password.as_ref().is_some() || patch.slug.is_some()),
        "blocking apply covers only non-password fields"
    );
    let now = now_ms();
    if let Some(Some(role)) = patch.default_role {
        set_default_role(state, role, now).map_err(|_| SettingsError::InvalidPayload)?;
    }
    if let Some(enabled) = patch.youtube_iframe {
        set_youtube_iframe(state, enabled, now);
    }
    if let Some(name) = patch.display_name.as_ref() {
        set_display_name(state, name.as_deref(), now).map_err(|_| SettingsError::InvalidPayload)?;
    }
    Ok(())
}

#[tokio::test]
async fn apply_is_all_or_nothing() {
    let saved = sample_state();
    // A valid password plus an overlong name: validation passes the
    // password shape, and the name refusal must persist nothing — the
    // handler only saves a fully applied patch.
    let validated = validate(
        &saved,
        &owner_actor(),
        true,
        false,
        patch(serde_json::json!({
            "joinPassword": "s3cret",
            "displayName": "n".repeat(65),
        })),
    )
    .expect("shapes validate");
    let mut stored = saved.clone();
    let mut next = saved.clone();
    let join = hash_join_change(&validated).await.expect("hashes");
    if apply_patch_with(&mut next, &validated, &join).is_ok() {
        stored = next;
    }
    assert_eq!(stored, saved, "refused patch persists nothing");
    // The happy path applies everything at once.
    let validated = validate(
        &saved,
        &owner_actor(),
        true,
        false,
        patch(serde_json::json!({
            "joinPassword": "s3cret",
            "defaultRole": "moderator",
            "youtubeIframe": true,
            "displayName": "  Lounge  ",
        })),
    )
    .expect("valid patch validates");
    let version = saved.room_security.admission_version;
    let mut next = saved.clone();
    let join = hash_join_change(&validated).await.expect("hashes");
    apply_patch_with(&mut next, &validated, &join).expect("applies");
    assert!(next.room_security.join_password_enabled);
    assert_eq!(next.room_security.default_join_role, Role::Moderator);
    assert_eq!(next.youtube_iframe, Some(true));
    assert_eq!(next.display_name.as_deref(), Some("Lounge"));
    assert_eq!(next.room_security.admission_version, version + 2);
}
