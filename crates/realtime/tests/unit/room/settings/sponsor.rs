use std::collections::BTreeMap;

use bakawatch_realtime::room::settings::SettingsRefusal;
use bakawatch_realtime::room::settings::sponsor::*;
use bakawatch_schema::room::RoomState;
use bakawatch_schema::room::SponsorBlockPatch;
use bakawatch_schema::room::{OwnerKind, SponsorMode, create_room_state};

fn room() -> RoomState {
    create_room_state("room-sb", "owner-1", OwnerKind::User, 100)
}

#[test]
fn default_room_skips_sponsor_and_only_shows_intro() {
    let state = room();
    let settings = state.sponsor_block.clone().unwrap_or_default();
    assert!(settings.enabled);
    assert!(settings.skips("sponsor"));
    assert!(settings.skips("selfpromo"));
    assert!(settings.skips("interaction"));
    assert!(!settings.skips("intro"));
    assert_eq!(settings.mode("intro"), SponsorMode::Show);
    assert_eq!(settings.mode("outro"), SponsorMode::Show);
}

#[test]
fn patch_sets_only_named_parts() {
    let mut state = room();
    let patch = SponsorBlockPatch {
        enabled: None,
        categories: BTreeMap::from([("sponsor".to_owned(), SponsorMode::Show)]),
    };
    set_sponsor_block(&mut state, &patch, 200).expect("valid patch");
    let settings = state.sponsor_block.expect("stored");
    assert!(settings.enabled, "absent enabled keeps the default");
    assert_eq!(settings.mode("sponsor"), SponsorMode::Show);
    assert_eq!(settings.mode("selfpromo"), SponsorMode::Skip);
    assert_eq!(state.updated_at, 200);
}

#[test]
fn toggle_off_turns_every_skip_off() {
    let mut state = room();
    let patch = SponsorBlockPatch {
        enabled: Some(false),
        categories: BTreeMap::new(),
    };
    set_sponsor_block(&mut state, &patch, 200).expect("valid patch");
    let settings = state.sponsor_block.expect("stored");
    assert!(!settings.skips("sponsor"));
}

#[test]
fn unknown_category_refuses_without_change() {
    let mut state = room();
    let patch = SponsorBlockPatch {
        enabled: Some(false),
        categories: BTreeMap::from([("poi_highlight".to_owned(), SponsorMode::Skip)]),
    };
    assert_eq!(
        set_sponsor_block(&mut state, &patch, 200),
        Err(SettingsRefusal::InvalidPayload)
    );
    assert!(state.sponsor_block.is_none());
    assert_eq!(state.updated_at, 100);
}
