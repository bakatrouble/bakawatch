use bakawatch_media::resolve::jellyfin::language::bcp47;

#[test]
fn iso_639_2_maps_to_iso_639_1() {
    assert_eq!(bcp47("eng").as_deref(), Some("en"));
    assert_eq!(bcp47("fre").as_deref(), Some("fr"));
    assert_eq!(bcp47("fra").as_deref(), Some("fr"));
    assert_eq!(bcp47("ger").as_deref(), Some("de"));
    assert_eq!(bcp47("deu").as_deref(), Some("de"));
    assert_eq!(bcp47("chi").as_deref(), Some("zh"));
    assert_eq!(bcp47("zho").as_deref(), Some("zh"));
    assert_eq!(bcp47("cze").as_deref(), Some("cs"));
    assert_eq!(bcp47("jpn").as_deref(), Some("ja"));
    assert_eq!(bcp47(" ENG ").as_deref(), Some("en"));
}

#[test]
fn language_without_639_1_uses_639_2() {
    assert_eq!(bcp47("haw").as_deref(), Some("haw"));
}

#[test]
fn no_language_codes_give_none() {
    assert_eq!(bcp47("und"), None);
    assert_eq!(bcp47("mul"), None);
    assert_eq!(bcp47("zxx"), None);
    assert_eq!(bcp47("  "), None);
    assert_eq!(bcp47(""), None);
}

#[test]
fn unknown_codes_pass_through() {
    assert_eq!(bcp47("qaa").as_deref(), Some("qaa"));
    assert_eq!(bcp47("xyz").as_deref(), Some("xyz"));
    assert_eq!(bcp47("pt-BR").as_deref(), Some("pt-br"));
}
