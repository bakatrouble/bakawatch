use bakawatch_media::resolve::track_order::*;

fn item(lang: &str, auto: bool) -> (String, bool) {
    (lang.to_owned(), auto)
}

#[test]
fn default_first_embedded_next_auto_last() {
    let tracks = vec![
        item("ar", true),
        item("es", false),
        item("en", false),
        item("de", true),
    ];
    let ordered = order_tracks(tracks, 2, |t| t.1, |t| t.0.clone());
    let langs: Vec<&str> = ordered.iter().map(|t| t.0.as_str()).collect();
    assert_eq!(langs, vec!["en", "es", "ar", "de"]);
}

#[test]
fn auto_default_stays_first() {
    let tracks = vec![item("en", false), item("ar", true)];
    let ordered = order_tracks(tracks, 1, |t| t.1, |t| t.0.clone());
    let langs: Vec<&str> = ordered.iter().map(|t| t.0.as_str()).collect();
    assert_eq!(langs, vec!["ar", "en"]);
}
