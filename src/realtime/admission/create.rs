//! Store-backed room creation: runs the admission decision, then claims the
//! slug atomically through `slugs.rs` (T04) and persists ownership through
//! T05's [`create_room_state`](super::super::state::create_room_state).

use thiserror::Error;

use super::{Admission, SlugMode, decide};
use crate::config::ServeConfig;
use crate::realtime::slugs::{self, SlugError};
use crate::realtime::state::{RoomState, create_room_state, now_ms};
use crate::realtime::store::RoomStoreError;
use crate::storage::valkey::{Store, StoreError};

/// A room [`create_room`] produced: freshly claimed (`created: true`) or an
/// already-claimed room the caller now joins (`created: false`).
#[derive(Clone, Debug, PartialEq)]
pub struct RoomCreated {
    /// Claimed (possibly normalized) slug.
    pub slug: String,
    /// Persisted room state (fresh or re-loaded).
    pub state: RoomState,
    /// `false` when the slug was already claimed (join path).
    pub created: bool,
}

/// Errors from [`create_room`].
#[derive(Debug, Error)]
pub enum AdmissionError {
    /// Creation refused; [`RejectReason::reason`](super::RejectReason::reason)
    /// is the wire code.
    #[error("room request rejected: {0}")]
    Rejected(super::RejectReason),
    /// The underlying Valkey command failed.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// Room record read/write failed.
    #[error(transparent)]
    RoomStore(#[from] RoomStoreError),
}

impl AdmissionError {
    /// Wire code for `room:join:rejected` (`internal` for store failures).
    #[must_use]
    pub fn reason(&self) -> &'static str {
        match self {
            Self::Rejected(reason) => reason.reason(),
            Self::Store(_) | Self::RoomStore(_) => "internal",
        }
    }
}

impl From<SlugError> for AdmissionError {
    fn from(error: SlugError) -> Self {
        match error {
            SlugError::Invalid => Self::Rejected(super::RejectReason::SlugInvalid),
            SlugError::Taken | SlugError::RetriesExhausted => {
                Self::Rejected(super::RejectReason::SlugTaken)
            }
            SlugError::Store(error) => Self::Store(error),
            SlugError::Room(error) => Self::RoomStore(error),
        }
    }
}

/// Decide, then atomically claim the slug via `slugs.rs`.
///
/// * Custom (account callers): an already-claimed slug joins
///   (`created: false`); a claim-race loss re-loads the winner and also
///   joins, and `slug_taken` is returned only when the winner's record is
///   unexpectedly gone. Custom rooms are permanent (SYNC-160); anonymous
///   callers can never reach this arm (`decide` rejects them first).
/// * Random: [`slugs::claim_random_slug`] generates and retries. Random
///   rooms are temporary (SYNC-160): swept after 24 h empty.
/// * The owner is the caller: account user id, or the anonymous `userId`
///   ([`OwnerKind`](crate::realtime::state::OwnerKind) accordingly), stored
///   via T05's [`create_room_state`].
pub async fn create_room(
    store: &Store,
    caller: &super::Caller,
    requested_slug: Option<&str>,
    config: &ServeConfig,
) -> Result<RoomCreated, AdmissionError> {
    let slug_mode = match decide(caller, requested_slug, false, config) {
        Admission::Create { slug_mode } => slug_mode,
        Admission::Reject(reason) => return Err(AdmissionError::Rejected(reason)),
        Admission::Join => unreachable!("decide with room_exists=false never joins"),
    };
    let owner_id = caller.user_id().to_owned();
    let owner_kind = caller.owner_kind();
    // Custom slugs are permanent, random slugs temporary (SYNC-160). The
    // flag rides inside the claimed JSON so the winner's record reads back
    // with it; old custom-slug records stay permanent via the migration
    // rule in `is_permanent` even when the flag is absent.
    let state_json = |slug: &str, permanent: bool| {
        let mut state = create_room_state(slug, &owner_id, owner_kind, now_ms());
        state.permanent = permanent;
        serde_json::to_string(&state).map_err(RoomStoreError::from)
    };

    match slug_mode {
        SlugMode::Custom(slug) => {
            if let Some(state) = store.get_room_state(&slug).await? {
                return Ok(RoomCreated {
                    slug,
                    state,
                    created: false,
                });
            }
            match slugs::claim_custom_slug(store, &slug, &state_json(&slug, true)?).await {
                Ok(slug) => {
                    // Won the claim but the row is unreadable (failover
                    // between the claim and the read): same code as the lost
                    // race below, per the function docs.
                    let state = match store.get_room_state(&slug).await? {
                        Some(state) => state,
                        None => {
                            return Err(AdmissionError::Rejected(super::RejectReason::SlugTaken));
                        }
                    };
                    Ok(RoomCreated {
                        slug,
                        state,
                        created: true,
                    })
                }
                Err(SlugError::Taken) => {
                    // Lost the race: the winner's record is authoritative.
                    if let Some(state) = store.get_room_state(&slug).await? {
                        Ok(RoomCreated {
                            slug,
                            state,
                            created: false,
                        })
                    } else {
                        Err(AdmissionError::Rejected(super::RejectReason::SlugTaken))
                    }
                }
                Err(error) => Err(error.into()),
            }
        }
        SlugMode::Random => {
            let slug =
                slugs::claim_random_slug(store, |candidate| state_json(candidate, false)).await?;
            // Same unreadable-winner rule as the custom arm above.
            let state = match store.get_room_state(&slug).await? {
                Some(state) => state,
                None => {
                    return Err(AdmissionError::Rejected(super::RejectReason::SlugTaken));
                }
            };
            Ok(RoomCreated {
                slug,
                state,
                created: true,
            })
        }
    }
}
