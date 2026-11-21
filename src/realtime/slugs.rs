//! Room slug validation, generation, and atomic claim (`PLAN.md` §2.8, §4).
//!
//! Custom slugs are trimmed, lowercased, and restricted to `[a-z0-9_-]`,
//! `1..=128` chars, excluding the reserved route names. Random slugs are
//! `petname 3.2.0` adverb–adjective–noun names (`-` separator); the bundled
//! word lists are lowercase `[a-z]` only, so output always satisfies the
//! custom charset. The claim is one atomic Lua step: `SET NX` on
//! `room:{id}:state` plus `SADD room:index`, plus `SADD user:{uid}:rooms`
//! when the stored state is user-owned (parsed from the state JSON inside
//! the script), so concurrent claims for one slug have exactly one winner
//! and the owner index never drifts from the winner's record.
//! [`release_slug`] frees a slug for reuse (called by room deletion, T25).

use thiserror::Error;

use crate::realtime::store::RoomStoreError;
use crate::storage::valkey::{Store, StoreError, keys};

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

/// Atomically claims `room:{id}:state` (`SET NX`), adds the id to
/// `room:index`, and — when the state JSON is user-owned (`ownerKind ==
/// "user") — adds the id to `user:{ownerId}:rooms` (anonymous-owned rooms
/// are never indexed). Returns `1` on claim, `0` when the slug is taken.
const CLAIM_SCRIPT: &str = r#"
if redis.call('SET', KEYS[1], ARGV[1], 'NX') == false then
  return 0
end
redis.call('SADD', KEYS[2], ARGV[2])
local ok, st = pcall(cjson.decode, ARGV[1])
if ok and type(st) == 'table' and st.ownerKind == 'user' and st.ownerId then
  redis.call('SADD', 'user:' .. st.ownerId .. ':rooms', ARGV[2])
end
return 1
"#;

/// Atomically removes the id from `room:index` and from its owner's
/// `user:{uid}:rooms` set (owner parsed from the stored state JSON), then
/// deletes `room:{id}:state`.
const RELEASE_SCRIPT: &str = r#"
local s = redis.call('GET', KEYS[1])
redis.call('SREM', KEYS[2], ARGV[1])
redis.call('DEL', KEYS[1])
if s then
  local ok, st = pcall(cjson.decode, s)
  if ok and type(st) == 'table' and st.ownerKind == 'user' and st.ownerId then
    redis.call('SREM', 'user:' .. st.ownerId .. ':rooms', ARGV[1])
  end
end
return 1
"#;

/// Slug errors. [`SlugError::reason`] carries the `room:join:rejected` code.
#[derive(Debug, Error)]
pub enum SlugError {
    /// Bad format or reserved name (`slug_invalid`).
    #[error("invalid slug")]
    Invalid,
    /// Lost the atomic claim race, or random retries exhausted (`slug_taken`).
    #[error("slug is already taken")]
    Taken,
    /// Random-claim collisions exceeded [`CLAIM_MAX_ATTEMPTS`] (`slug_taken`).
    #[error("could not claim a free random slug")]
    RetriesExhausted,
    /// The underlying Valkey command failed.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// The room JSON for a random candidate failed to serialize. Carries the
    /// [`RoomStoreError`] so callers keep the store/json distinction instead
    /// of collapsing it into a slug-taken signal.
    #[error(transparent)]
    Room(#[from] RoomStoreError),
}

impl SlugError {
    /// Wire code for `room:join:rejected` (PLAN §2.3).
    #[must_use]
    pub fn reason(&self) -> &'static str {
        match self {
            Self::Invalid => "slug_invalid",
            Self::Taken | Self::RetriesExhausted => "slug_taken",
            Self::Store(_) | Self::Room(_) => "internal",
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
/// from the bundled `petname` word lists (SYNC-160 migration: old room
/// records without the permanence flag count as permanent unless they look
/// like this). Membership-tested against the default (medium) lists, so a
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

/// Run [`CLAIM_SCRIPT`]: `true` when this caller won the slug.
async fn claim(store: &Store, slug: &str, state_json: &str) -> Result<bool, SlugError> {
    let state_key = keys::room_state(slug);
    let claimed: i32 = store
        .eval(
            CLAIM_SCRIPT,
            &[state_key.as_str(), keys::room_index()],
            &[state_json, slug],
        )
        .await?;
    Ok(claimed == 1)
}

/// Normalize `raw` and atomically claim it, storing `state_json`.
/// The first claim wins; losers get [`SlugError::Taken`].
pub async fn claim_custom_slug(
    store: &Store,
    raw: &str,
    state_json: &str,
) -> Result<String, SlugError> {
    let slug = normalize_custom_slug(raw)?;
    if claim(store, &slug, state_json).await? {
        Ok(slug)
    } else {
        Err(SlugError::Taken)
    }
}

/// Generate random slugs and claim the first free one. `make_state` builds
/// the room JSON for a candidate slug: serialization stays fallible (a
/// swallowed error would persist a corrupt record) and surfaces as
/// [`SlugError::Room`]. Retries on collision and on any charset miss
/// (defensive; petname output always matches), then
/// [`SlugError::RetriesExhausted`].
pub async fn claim_random_slug(
    store: &Store,
    make_state: impl Fn(&str) -> Result<String, RoomStoreError>,
) -> Result<String, SlugError> {
    for _ in 0..CLAIM_MAX_ATTEMPTS {
        let slug = generate_random_slug();
        if !is_valid_slug(&slug) {
            continue;
        }
        if claim(store, &slug, &make_state(&slug)?).await? {
            return Ok(slug);
        }
    }
    Err(SlugError::RetriesExhausted)
}

/// Free a slug: remove the id from `room:index` and delete `room:{id}:state`
/// in one atomic step. Called by room deletion (T25).
pub async fn release_slug(store: &Store, slug: &str) -> Result<(), SlugError> {
    let state_key = keys::room_state(slug);
    let _: () = store
        .eval(
            RELEASE_SCRIPT,
            &[state_key.as_str(), keys::room_index()],
            &[slug],
        )
        .await?;
    Ok(())
}
#[cfg(test)]
#[path = "slugs_tests.rs"]
mod tests;
