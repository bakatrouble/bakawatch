use bakawatch_schema::instant::from_unix_millis;
use bakawatch_schema::room::OwnerKind;
use bakawatch_schema::room::RoomState;
use bakawatch_schema::room::create_room_state;
use bakawatch_schema::room::rules::display_name::*;

fn sample_state() -> RoomState {
    create_room_state("room-1", "owner-1", OwnerKind::User, 1_700_000_000_000)
}

#[test]
fn set_trims_and_clears_on_blank() {
    let mut s = sample_state();
    assert_eq!(s.display_name, None);
    set_display_name(&mut s, Some("  Cozy Movie Night  "), 100).expect("set");
    assert_eq!(s.display_name.as_deref(), Some("Cozy Movie Night"));
    assert_eq!(s.updated_at, from_unix_millis(100));
    // Blank (or missing) clears back to the slug.
    set_display_name(&mut s, Some("   "), 200).expect("clear");
    assert_eq!(s.display_name, None);
    set_display_name(&mut s, None, 300).expect("clear");
    assert_eq!(s.display_name, None);
    assert_eq!(s.updated_at, from_unix_millis(300));
}

#[test]
fn rejects_overlong_and_control_characters() {
    let mut s = sample_state();
    let long = "n".repeat(MAX_ROOM_DISPLAY_NAME_LEN + 1);
    assert_eq!(
        set_display_name(&mut s, Some(&long), 100),
        Err(DisplayNameError::TooLong)
    );
    assert_eq!(s.display_name, None, "rejected change stores nothing");
    // Exactly 64 characters (counted in chars, not bytes) still fits,
    // unicode included.
    let ok = "カ".repeat(MAX_ROOM_DISPLAY_NAME_LEN);
    set_display_name(&mut s, Some(&ok), 101).expect("64 chars fit");
    assert_eq!(s.display_name.as_deref(), Some(ok.as_str()));
    assert_eq!(
        set_display_name(&mut s, Some("bad\x07name"), 102),
        Err(DisplayNameError::InvalidCharacters)
    );
    assert_eq!(
        set_display_name(&mut s, Some("bad\nname"), 103),
        Err(DisplayNameError::InvalidCharacters)
    );
    assert_eq!(s.display_name.as_deref(), Some(ok.as_str()));
}

#[test]
fn leaves_admission_alone() {
    let mut s = sample_state();
    let version = s.room_security.admission_version;
    set_display_name(&mut s, Some("Lounge"), 100).expect("set");
    assert_eq!(s.room_security.admission_version, version);
}
