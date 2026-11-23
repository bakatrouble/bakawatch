//! Pure room-slug validation and generation.
//!
//! The charset rule, the random `petname` generation, and the random-shape
//! check are pure — no store, no JSON errors. The atomic Valkey claims
//! (`claim_custom_slug`, `claim_random_slug`, `release_slug`),
//! `SlugError`, and the store-flavored `normalize_custom_slug` live in
//! `bakawatch-ws` (`realtime::room::lifecycle::slugs`): normalizing returns the store-flavored
//! error and claiming touches Valkey.
//!
//! Custom slugs are trimmed, lowercased, and restricted to `[a-z0-9_-]`,
//! `1..=128` chars, excluding the reserved route names. Random slugs are
//! `petname 3.2.0` adverb–adjective–noun names (`-` separator); the bundled
//! word lists are lowercase `[a-z]` only, so output always satisfies the
//! custom charset.

use bakawatch_schema::room::RoomState;

/// Maximum slug length (1–128 chars, same bound as `roomId`).
pub const MAX_SLUG_LENGTH: usize = 128;
/// Words per random slug (adverb–adjective–noun).
pub const RANDOM_SLUG_WORDS: u8 = 3;
/// Separator for random slugs; `-` is inside the custom slug charset.
pub const RANDOM_SLUG_SEPARATOR: &str = "-";

/// Slugs that are never claimable: route and API names.
pub const RESERVED_SLUGS: &[&str] = &[
    "api", "room", "login", "register", "account", "admin", "privacy", "terms", "imprint", "_next",
];

/// `true` when `slug` is `1..=128` chars over `[a-z0-9_-]`.
#[must_use]
pub fn is_valid_slug(slug: &str) -> bool {
    !slug.is_empty()
        && slug.len() <= MAX_SLUG_LENGTH
        && slug
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

/// One `petname` adverb–adjective–noun slug. The bundled word lists are
/// lowercase `[a-z]` only, so with the `-` separator the output always
/// satisfies [`is_valid_slug`]; callers still check, defensively.
#[must_use]
pub fn generate_random_slug() -> String {
    petname::petname(RANDOM_SLUG_WORDS, RANDOM_SLUG_SEPARATOR).unwrap_or_default()
}

/// `true` when `slug` has the random-petname shape: adverb–adjective–noun
/// from the bundled `petname` word lists (records without the permanence
/// flag count as permanent unless they look like this). Membership-tested against the default (medium) lists, so a
/// custom slug that merely has two dashes (`my-cool-room`) still counts as
/// custom unless its words happen to be petname words in order.
#[must_use]
pub fn looks_like_random_slug(slug: &str) -> bool {
    let mut parts = slug.split(RANDOM_SLUG_SEPARATOR);
    let (Some(adverb), Some(adjective), Some(noun)) = (parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    if parts.next().is_some() {
        return false;
    }
    let lists = petname::Petnames::default();
    lists.adverbs.contains(&adverb)
        && lists.adjectives.contains(&adjective)
        && lists.nouns.contains(&noun)
}

/// Why [`normalize_custom_slug`] refused a candidate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlugNormalizeError {
    /// Bad format or reserved name.
    Invalid,
}

/// Trim + lowercase a custom slug candidate, then enforce length, charset,
/// and the reserved list. Pure: `bakawatch-ws` maps this to
/// its store-flavored `SlugError::Invalid`.
pub fn normalize_custom_slug(raw: &str) -> Result<String, SlugNormalizeError> {
    let slug = raw.trim().to_lowercase();
    if !is_valid_slug(&slug) || RESERVED_SLUGS.contains(&slug.as_str()) {
        return Err(SlugNormalizeError::Invalid);
    }
    Ok(slug)
}

/// Effective permanence: the stored flag, or a custom (non-random-petname)
/// slug. Custom-slug rooms stay permanent without a rewrite; only random-shaped
/// slugs rely on the flag.
#[must_use]
pub fn is_permanent(state: &RoomState) -> bool {
    state.permanent || !crate::slugs::looks_like_random_slug(&state.room_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn random_slug_charset() {
        for _ in 0..500 {
            let slug = generate_random_slug();
            assert!(is_valid_slug(&slug), "{slug:?} must match [a-z0-9_-]");
            assert_eq!(slug.to_lowercase(), slug, "{slug:?} must be lowercase");
            assert!(looks_like_random_slug(&slug), "{slug:?} must look random");
        }
        // Custom slugs fail the shape check (membership, not dash count).
        for custom in [
            "my-room",
            "a-b-c",
            "my-cool-room",
            "UPPER-X-Y",
            "x-y",
            "a-b-c-d",
        ] {
            assert!(!looks_like_random_slug(custom), "{custom:?} is custom");
        }
    }
}
