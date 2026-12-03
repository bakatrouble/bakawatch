use bakawatch_media::resolve::jellyfin::fonts::{family_of, referenced_families};

#[test]
fn names_come_from_styles_and_overrides() {
    let ass = "[V4+ Styles]\nStyle: Default,Arial,20\nStyle: Sign,Swis721 BT,30\n\
               [Events]\nDialogue: 0,0:00:01.00,0:00:02.00,Sign,,0,0,0,,{\\fnBolero script}hi\n";
    let names = referenced_families(ass);
    assert!(names.contains("arial"));
    assert!(names.contains("swis721 bt"));
    assert!(names.contains("bolero script"));
    assert_eq!(names.len(), 3);
}

#[test]
fn fallback_names_drop_hash_and_style() {
    assert_eq!(family_of("Swis721 BT-Roman-490ef6dd.ttf"), "swis721 bt");
    assert_eq!(
        family_of("Bolero script-Regular-64ccf145.ttf"),
        "bolero script"
    );
    assert_eq!(family_of("arial.ttf"), "arial");
    assert_eq!(family_of("Some-Font.ttf"), "some-font");
}
