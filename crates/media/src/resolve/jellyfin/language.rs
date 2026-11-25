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
