//! Language tags from Jellyfin stream metadata (SYNC-246).
//!
//! Jellyfin reports `Language` as an ISO 639-2 code (`eng`, `jpn`, `fre`).
//! The wire wants BCP-47, so the common three-letter codes map to their
//! two-letter form. Anything else with a hyphen or a two-letter shape passes
//! through; `und` and empty values carry no language.

/// Three-letter code (bibliographic or terminology form) → ISO 639-1.
const ISO_639_2: &[(&str, &str)] = &[
    ("ara", "ar"),
    ("bul", "bg"),
    ("cat", "ca"),
    ("ces", "cs"),
    ("cze", "cs"),
    ("dan", "da"),
    ("deu", "de"),
    ("ger", "de"),
    ("dut", "nl"),
    ("nld", "nl"),
    ("ell", "el"),
    ("gre", "el"),
    ("eng", "en"),
    ("fin", "fi"),
    ("fra", "fr"),
    ("fre", "fr"),
    ("heb", "he"),
    ("hin", "hi"),
    ("hrv", "hr"),
    ("hun", "hu"),
    ("ind", "id"),
    ("ita", "it"),
    ("jpn", "ja"),
    ("kor", "ko"),
    ("msa", "ms"),
    ("may", "ms"),
    ("nor", "no"),
    ("nob", "nb"),
    ("pol", "pl"),
    ("por", "pt"),
    ("ron", "ro"),
    ("rum", "ro"),
    ("rus", "ru"),
    ("slk", "sk"),
    ("slo", "sk"),
    ("slv", "sl"),
    ("spa", "es"),
    ("srp", "sr"),
    ("swe", "sv"),
    ("tha", "th"),
    ("tur", "tr"),
    ("ukr", "uk"),
    ("vie", "vi"),
    ("zho", "zh"),
    ("chi", "zh"),
];

/// BCP-47 tag for a Jellyfin `Language` value, `None` when there is none
/// (empty or `und`).
#[must_use]
pub fn bcp47(raw: &str) -> Option<String> {
    let code = raw.trim().to_ascii_lowercase();
    if code.is_empty() || code == "und" {
        return None;
    }
    if let Some((_, two)) = ISO_639_2.iter().find(|(three, _)| *three == code) {
        return Some((*two).to_owned());
    }
    Some(code)
}

#[cfg(test)]
mod tests {
    use super::bcp47;

    #[test]
    fn iso_639_2_maps_to_bcp47() {
        assert_eq!(bcp47("eng").as_deref(), Some("en"));
        assert_eq!(bcp47("jpn").as_deref(), Some("ja"));
        assert_eq!(bcp47("fre").as_deref(), Some("fr"));
        assert_eq!(bcp47("fra").as_deref(), Some("fr"));
        assert_eq!(bcp47(" ENG ").as_deref(), Some("en"));
    }

    #[test]
    fn unknown_or_empty_values() {
        assert_eq!(bcp47("und"), None);
        assert_eq!(bcp47("  "), None);
        assert_eq!(bcp47("pt-BR").as_deref(), Some("pt-br"));
        assert_eq!(bcp47("xyz").as_deref(), Some("xyz"));
    }
}
