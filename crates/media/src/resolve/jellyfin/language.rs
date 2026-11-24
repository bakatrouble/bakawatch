//! Language tags from Jellyfin stream metadata (SYNC-246).
//!
//! Jellyfin reports `Language` as an ISO 639-2 code (`eng`, `jpn`, `fre`).
//! The wire wants BCP-47. The `rust_iso639` table maps each code to its
//! ISO 639-1 form when one exists, else to its 639-2/T code (valid BCP-47,
//! e.g. `haw`). Lookup order: 639-2/B, then 639-2/T, then 639-3. `und`,
//! `mul` and `zxx` carry no language. Anything else passes through.

use rust_iso639::{LanguageCode, from_code_2b, from_code_2t, from_code_3};

/// Codes that name no language (undetermined, multiple, no linguistic content).
const NO_LANGUAGE: &[&str] = &["und", "mul", "zxx"];

/// BCP-47 tag for a Jellyfin `Language` value, `None` when there is none
/// (empty, or a code that names no language).
#[must_use]
pub fn bcp47(raw: &str) -> Option<String> {
    let code = raw.trim().to_ascii_lowercase();
    if code.is_empty() {
        return None;
    }
    let Some(entry) = lookup(&code) else {
        return Some(code);
    };
    if NO_LANGUAGE.contains(&entry.code_2t) {
        return None;
    }
    let tag = if entry.code.is_empty() {
        entry.code_2t
    } else {
        entry.code
    };
    Some(tag.to_owned())
}

fn lookup(code: &str) -> Option<LanguageCode> {
    from_code_2b(code)
        .or_else(|| from_code_2t(code))
        .or_else(|| from_code_3(code))
}

#[cfg(test)]
mod tests {
    use super::bcp47;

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
}
