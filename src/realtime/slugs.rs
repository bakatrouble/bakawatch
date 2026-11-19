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

use crate::storage::valkey::{Store, StoreError, keys};

/// Maximum slug length (PLAN §2.8: 1–128 chars, same bound as the old `roomId`).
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
/// the room JSON for a candidate slug. Retries on collision and on any
/// charset miss (defensive; petname output always matches), then
/// [`SlugError::RetriesExhausted`].
pub async fn claim_random_slug(
    store: &Store,
    make_state: impl Fn(&str) -> String,
) -> Result<String, SlugError> {
    for _ in 0..CLAIM_MAX_ATTEMPTS {
        let slug = generate_random_slug();
        if !is_valid_slug(&slug) {
            continue;
        }
        if claim(store, &slug, &make_state(&slug)).await? {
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

    /// The claim/release Lua scripts parse the state JSON for `ownerId` /
    /// `ownerKind` (`user`), so the serialized field names are a contract:
    /// a rename here must update both scripts.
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

    fn live_url() -> String {
        std::env::var("VALKEY_TEST_URL")
            .expect("VALKEY_TEST_URL must be set (e.g. redis://127.0.0.1:PORT)")
    }

    fn unique_tag() -> String {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        format!("{}-{}", std::process::id(), nanos % 1_000_000_000)
    }

    async fn is_indexed(store: &Store, slug: &str) -> bool {
        const SISMEMBER: &str = "return redis.call('SISMEMBER', KEYS[1], ARGV[1])";
        let present: i32 = store
            .eval(SISMEMBER, &[keys::room_index()], &[slug])
            .await
            .expect("sismember");
        present == 1
    }

    /// Live-Valkey race: N concurrent claims for one slug yield exactly one
    /// winner; release frees the slug. Ignored by default; run with a real
    /// Valkey, e.g.: `VALKEY_TEST_URL=redis://127.0.0.1:PORT cargo test -- --ignored`
    #[ignore = "needs live Valkey: set VALKEY_TEST_URL and run with -- --ignored"]
    #[tokio::test]
    async fn live_valkey_slug_claim_race() {
        let store = Store::connect(&live_url()).await.expect("connect");
        let tag = unique_tag();
        let slug = format!("race-{tag}");
        release_slug(&store, &slug).await.expect("pre-clean");

        let mut tasks = Vec::new();
        for _ in 0..16 {
            let s = store.clone();
            let id = slug.clone();
            tasks.push(tokio::spawn(async move {
                claim_custom_slug(&s, &id, "{}").await
            }));
        }
        let mut wins = 0;
        for task in tasks {
            match task.await.expect("join").map(|_| ()) {
                Ok(()) => wins += 1,
                Err(SlugError::Taken) => {}
                Err(other) => panic!("unexpected claim error: {other}"),
            }
        }
        assert_eq!(wins, 1, "exactly one concurrent claim must win");
        assert!(
            is_indexed(&store, &slug).await,
            "winner must be in room:index"
        );

        // Random claim lands a valid slug; release frees state + index entry.
        let random = claim_random_slug(&store, |_| r#"{"random":true}"#.to_owned())
            .await
            .expect("random claim");
        assert!(is_valid_slug(&random));
        release_slug(&store, &random).await.expect("release random");
        assert_eq!(
            store.get(&keys::room_state(&random)).await.expect("get"),
            None
        );
        assert!(!is_indexed(&store, &random).await);

        release_slug(&store, &slug).await.expect("cleanup");
        assert_eq!(
            store.get(&keys::room_state(&slug)).await.expect("get"),
            None
        );
        assert!(!is_indexed(&store, &slug).await);
    }

    /// Live-Valkey: custom claim is idempotent-safe (second claim loses) and
    /// release allows an immediate re-claim of the same slug.
    #[ignore = "needs live Valkey: set VALKEY_TEST_URL and run with -- --ignored"]
    #[tokio::test]
    async fn live_valkey_slug_reclaim_after_release() {
        let store = Store::connect(&live_url()).await.expect("connect");
        let slug = format!("reclaim-{}", unique_tag());
        release_slug(&store, &slug).await.expect("pre-clean");

        claim_custom_slug(&store, &slug, r#"{"v":1}"#)
            .await
            .expect("first");
        assert!(
            claim_custom_slug(&store, &slug, r#"{"v":2}"#)
                .await
                .is_err()
        );
        assert_eq!(
            store
                .get(&keys::room_state(&slug))
                .await
                .expect("get")
                .as_deref(),
            Some(r#"{"v":1}"#),
            "loser must not overwrite the winner's state"
        );
        release_slug(&store, &slug).await.expect("release");
        claim_custom_slug(&store, &slug, r#"{"v":3}"#)
            .await
            .expect("re-claim");
        release_slug(&store, &slug).await.expect("cleanup");
    }
}
