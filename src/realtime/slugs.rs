//! Room slug validation and generation (`PLAN.md` §2.8).
//!
//! Custom slugs are trimmed, lowercased, and restricted to `[a-z0-9_-]`,
//! `1..=128` chars, excluding the reserved route names. Random slugs are
//! `petname 3.2.0` adverb–adjective–noun names (`-` separator); the bundled
//! word lists are lowercase `[a-z]` only, so output always satisfies the
//! custom charset.
//!
//! SYNC-186: Valkey holds no slug-keyed claim families. The first-claim-wins
//! rule lives in the SQL unique slug index (the row insert is the commit
//! point); Valkey records live under the immutable internal id.

use thiserror::Error;

use crate::storage::valkey::StoreError;

/// Maximum slug length (PLAN §2.8: 1–128 chars, same bound as `roomId`).
pub const MAX_SLUG_LENGTH: usize = 128;
/// Words per random slug (adverb–adjective–noun).
pub const RANDOM_SLUG_WORDS: u8 = 3;
/// Separator for random slugs; `-` is inside the custom slug charset.
pub const RANDOM_SLUG_SEPARATOR: &str = "-";
/// Random-claim attempts before giving up.
pub const CLAIM_MAX_ATTEMPTS: usize = 8;

/// Slugs that are never claimable (PLAN §2.8): route and API names.
pub const RESERVED_SLUGS: &[&str] = &[
    "api", "room", "login", "register", "account", "admin", "privacy", "terms", "imprint", "_next",
];

/// Slug errors. [`SlugError::reason`] carries the `room:join:rejected` code.
#[derive(Debug, Error)]
pub enum SlugError {
    /// Bad format or reserved name (`slug_invalid`).
    #[error("invalid slug")]
    Invalid,
    /// Lost the claim race, or random retries exhausted (`slug_taken`).
    #[error("slug is already taken")]
    Taken,
    /// Random-claim collisions exceeded [`CLAIM_MAX_ATTEMPTS`] (`slug_taken`).
    #[error("could not claim a free random slug")]
    RetriesExhausted,
    /// The underlying Valkey command failed.
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl SlugError {
    /// Wire code for `room:join:rejected` (PLAN §2.3).
    #[must_use]
    pub fn reason(&self) -> &'static str {
        match self {
            Self::Invalid => "slug_invalid",
            Self::Taken | Self::RetriesExhausted => "slug_taken",
            Self::Store(_) => "internal",
        }
    }
}

/// `true` when `slug` is `1..=128` chars over `[a-z0-9_-]`.
#[must_use]
pub fn is_valid_slug(slug: &str) -> bool {
    !slug.is_empty()
        && slug.len() <= MAX_SLUG_LENGTH
        && slug
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

/// Trim + lowercase a custom slug candidate, then enforce length, charset,
/// and the reserved list (PLAN §2.8).
pub fn normalize_custom_slug(raw: &str) -> Result<String, SlugError> {
    let slug = raw.trim().to_lowercase();
    if !is_valid_slug(&slug) || RESERVED_SLUGS.contains(&slug.as_str()) {
        return Err(SlugError::Invalid);
    }
    Ok(slug)
}

/// One `petname` adverb–adjective–noun slug. The bundled word lists are
/// lowercase `[a-z]` only, so with the `-` separator the output always
/// satisfies [`is_valid_slug`]; callers still check, defensively.
#[must_use]
pub fn generate_random_slug() -> String {
    petname::petname(RANDOM_SLUG_WORDS, RANDOM_SLUG_SEPARATOR).unwrap_or_default()
}

/// `true` when `slug` has the random-petname shape: adverb–adjective–noun
/// from the bundled `petname` word lists. Kept for the random-slug charset
/// test; permanence no longer uses it (SYNC-186: the stored flag only).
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validation_table() {
        for valid in ["a", "my-room_42", "x-y_z-9", &"s".repeat(128)] {
            assert!(is_valid_slug(valid), "{valid:?} should be valid");
            assert_eq!(normalize_custom_slug(valid).expect("valid"), valid);
        }
        // Uppercase is lowercased, surrounding whitespace trimmed.
        assert_eq!(
            normalize_custom_slug("  My-ROOM_7 ").expect("norm"),
            "my-room_7"
        );
        // Too long, empty, bad chars.
        for invalid in [
            "",
            "   ",
            &"s".repeat(129),
            "has space",
            "dot.name",
            "ünïcode",
            "a/b",
            "UPPER_TOO_LONG_".repeat(20).as_str(),
        ] {
            assert!(
                normalize_custom_slug(invalid).is_err(),
                "{invalid:?} invalid"
            );
        }
        assert!(!is_valid_slug(&"s".repeat(129)));
        // Reserved names, in any case.
        for reserved in RESERVED_SLUGS {
            assert!(
                normalize_custom_slug(reserved).is_err(),
                "{reserved} reserved"
            );
            assert!(
                normalize_custom_slug(&reserved.to_uppercase()).is_err(),
                "{reserved} reserved in uppercase"
            );
        }
        // Error reasons match the wire codes.
        assert_eq!(SlugError::Invalid.reason(), "slug_invalid");
        assert_eq!(SlugError::Taken.reason(), "slug_taken");
        assert_eq!(SlugError::RetriesExhausted.reason(), "slug_taken");
    }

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

    #[test]
    fn claim_scripts_owner_field_contract() {
        use crate::realtime::state::{OwnerKind, create_room_state};
        let owned = create_room_state("r1", "u1", OwnerKind::User, 7);
        let json = serde_json::to_string(&owned).expect("serialize");
        let value: serde_json::Value = serde_json::from_str(&json).expect("parse");
        assert_eq!(value["ownerId"], "u1");
        assert_eq!(value["ownerKind"], "user");
        let anon = create_room_state("r2", "a1", OwnerKind::Anonymous, 7);
        let json = serde_json::to_string(&anon).expect("serialize");
        let value: serde_json::Value = serde_json::from_str(&json).expect("parse");
        assert_eq!(value["ownerKind"], "anonymous");
    }
}
