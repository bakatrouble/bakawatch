use bakawatch_schema::http::rooms::*;
use bakawatch_schema::room::{Role, SponsorBlockPatch, SponsorMode};

fn patch(json: serde_json::Value) -> RoomSettingsPatch {
    serde_json::from_value(json).expect("patch parses")
}

#[test]
fn empty_body_changes_nothing() {
    let parsed = patch(serde_json::json!({}));
    assert_eq!(parsed.join_password, None);
    assert_eq!(parsed.default_role, None);
    assert_eq!(parsed.youtube_iframe, None);
    assert_eq!(parsed.display_name, None);
    assert_eq!(parsed.slug, None);
}

#[test]
fn tristate_distinguishes_absent_null_and_value() {
    let parsed = patch(serde_json::json!({
        "joinPassword": null,
        "youtubeIframe": true,
        "displayName": "Lounge",
    }));
    assert_eq!(parsed.join_password, Some(None));
    assert_eq!(parsed.youtube_iframe, Some(Some(true)));
    assert_eq!(parsed.display_name, Some(Some("Lounge".to_owned())));
    assert_eq!(parsed.default_role, None);
}

#[test]
fn default_role_accepts_guest_and_cohost() {
    let parsed = patch(serde_json::json!({ "defaultRole": "cohost" }));
    assert_eq!(parsed.default_role, Some(Some(Role::CoHost)));
    let parsed = patch(serde_json::json!({ "defaultRole": "guest" }));
    assert_eq!(parsed.default_role, Some(Some(Role::Guest)));
}

#[test]
fn role_writes_cohost_and_reads_legacy_moderator() {
    assert_eq!(
        serde_json::to_value(Role::CoHost).expect("role json"),
        serde_json::json!("cohost")
    );
    // Live room records written before the rename still hold "moderator".
    let legacy: Role = serde_json::from_value(serde_json::json!("moderator")).expect("legacy");
    assert_eq!(legacy, Role::CoHost);
}

#[test]
fn sponsor_block_patch_takes_the_switch_and_named_categories() {
    let parsed = patch(serde_json::json!({
        "sponsorBlock": { "enabled": false, "categories": { "sponsor": "show", "intro": "skip" } },
    }));
    let block = parsed.sponsor_block.expect("sponsorBlock present");
    assert_eq!(block.enabled, Some(false));
    assert_eq!(block.categories.get("sponsor"), Some(&SponsorMode::Show));
    assert_eq!(block.categories.get("intro"), Some(&SponsorMode::Skip));
    let parsed = patch(serde_json::json!({ "sponsorBlock": {} }));
    assert_eq!(parsed.sponsor_block, Some(SponsorBlockPatch::default()));
    assert_eq!(patch(serde_json::json!({})).sponsor_block, None);
}

#[test]
fn wrongly_typed_values_reject_the_body() {
    for body in [
        serde_json::json!({ "joinPassword": 42 }),
        serde_json::json!({ "youtubeIframe": "yes" }),
        serde_json::json!({ "displayName": 42 }),
        serde_json::json!({ "defaultRole": "superadmin" }),
        serde_json::json!({ "defaultRole": 42 }),
        serde_json::json!({ "slug": 42 }),
        serde_json::json!({ "sponsorBlock": { "categories": { "sponsor": "maybe" } } }),
        serde_json::json!({ "sponsorBlock": { "enabled": "yes" } }),
    ] {
        assert!(
            serde_json::from_value::<RoomSettingsPatch>(body.clone()).is_err(),
            "rejects {body}"
        );
    }
}
