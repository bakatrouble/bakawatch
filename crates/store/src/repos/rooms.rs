//! Durable room registry rows: find or list a room, rename it, remove it, and
//! list sweeper candidates. Rows are written by the claim path (`LiveRoomsRepo::claim_record`).
//!
//! The SQL registry ([`SqlStore`]) is the only
//! implementation. A row holds the durable half of the record plus the
//! extracted columns the owner listing and sweep filter need; reads merge
//! the live half from the `room:{id}:state` Valkey key. The slug claim and
//! the key families a rename relocates sit in [`crate::store`].
//!
//! The slug rules are also here: [`is_valid_slug`], [`generate_random_slug`],
//! [`normalize_custom_slug`], and [`is_permanent`] are pure and used by the
//! SQL registry, the realtime engine and the API alike.

use bakawatch_schema::room::{OwnerKind, RoomState};
use time::OffsetDateTime;

use crate::sql::{SqlStore, SqlStoreError};

/// Inputs for one room row: the room slug, creator, permanence, and display
/// name. `now_ms` stamps the fresh record (creator/creation time and the initial
/// empty age). Used by the SQL contract checks.
#[derive(Debug, Clone, Copy)]
pub struct RoomRegistration<'a> {
    /// Room slug (`room:{id}`); claimed atomically, first claim wins.
    pub slug: &'a str,
    /// Creator id (account uid for users, browser id for anonymous creators).
    /// The creator starts as the room's first owner.
    pub creator_id: &'a str,
    /// Whether the creator is a logged-in account or anonymous.
    pub creator_kind: OwnerKind,
    /// Custom-slug rooms are permanent (never swept); random-slug rooms are
    /// temporary.
    pub permanent: bool,
    /// Optional display name; `None` falls back to the slug.
    pub display_name: Option<&'a str>,
    /// Clock reading in unix millis: the creation time, and the playback clock
    /// the fresh record starts on (`create_room_state`).
    pub now_ms: i64,
}

/// Outcome of a room rename: the moved record, or why the
/// room did not move. `Taken` and `NotFound` change nothing.
#[derive(Clone, Debug, PartialEq)]
pub enum RenameOutcome {
    /// The room now lives under the new slug (record carries the new
    /// `room_id` and `permanent: true`). Boxed: the record dwarfs the
    /// refusal variants.
    Renamed(Box<RoomState>),
    /// The new slug is already claimed; the source room is untouched.
    Taken,
    /// No room lives under the source slug; nothing was created.
    NotFound,
}

/// Durable room registry (SQL). The whole record with its live half is
/// [`LiveRoomsRepo`](crate::repos::LiveRoomsRepo).
#[derive(Clone, Debug)]
pub struct RoomsRepo {
    pub(crate) sql: SqlStore,
}

impl RoomsRepo {
    /// The durable room with this slug, merged with its live half.
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn find_room(&self, slug: &str) -> Result<Option<RoomState>, SqlStoreError> {
        self.sql.find_room(slug).await
    }

    /// Rooms owned by `uid`, merged with their live halves.
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn list_owned_rooms(&self, uid: &str) -> Result<Vec<RoomState>, SqlStoreError> {
        self.sql.list_owned_rooms(uid).await
    }

    /// Remove a room's registry row.
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn remove_room(&self, room_id: &str) -> Result<(), SqlStoreError> {
        self.sql.remove_room(room_id).await
    }

    /// Rename a room's slug in the registry.
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn rename_room(
        &self,
        old_slug: &str,
        new_slug: &str,
        now: OffsetDateTime,
    ) -> Result<RenameOutcome, SqlStoreError> {
        self.sql.rename_room(old_slug, new_slug, now).await
    }

    /// Rooms empty since at or before `cutoff` (the sweep's `now - TTL`).
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn sweep_candidates(
        &self,
        cutoff: OffsetDateTime,
    ) -> Result<Vec<RoomState>, SqlStoreError> {
        self.sql.sweep_candidates(cutoff).await
    }

    /// The live room state for `slug`.
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn live_room_state(&self, slug: &str) -> Result<Option<RoomState>, SqlStoreError> {
        self.sql.live_room_state(slug).await
    }
}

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
    state.permanent || !crate::repos::rooms::looks_like_random_slug(&state.room_id)
}
