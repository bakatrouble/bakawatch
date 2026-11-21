//! Store-backed room creation: runs the admission decision, then registers
//! through the [`RoomRegistry`](crate::storage::RoomRegistry) shim (SYNC-186:
//! the slug doubles as the internal id here; production creation goes
//! through the SQL registry in `store_join`, which inserts the row first and
//! writes Valkey under the new id).

use thiserror::Error;

use super::{Admission, SlugMode, decide};
use crate::config::ServeConfig;
use crate::realtime::slugs::{self, SlugError};
use crate::realtime::state::{RoomState, now_ms};
use crate::realtime::store::RoomStoreError;
use crate::storage::valkey::{Store, StoreError};
use crate::storage::{RoomRegistration, RoomRegistry};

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
        }
    }
}

/// Decide, then register through the [`RoomRegistry`] shim.
///
/// * Custom (account callers): an already-claimed slug joins
///   (`created: false`); a claim-race loss re-loads the winner and also
///   joins, and `slug_taken` is returned only when the winner's record is
///   unexpectedly gone. Custom rooms are permanent; anonymous callers can
///   never reach this arm (`decide` rejects them first).
/// * Random: generate and retry. Random rooms are temporary: swept after
///   24 h empty.
/// * The owner is the caller: account user id, or the anonymous `userId`
///   accordingly.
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
    let now = now_ms();

    match slug_mode {
        SlugMode::Custom(slug) => {
            if let Some(state) = store.get_room_state(&slug).await? {
                return Ok(RoomCreated {
                    slug,
                    state,
                    created: false,
                });
            }
            match store
                .register_room(RoomRegistration {
                    slug: &slug,
                    owner_id: &owner_id,
                    owner_kind,
                    permanent: true,
                    display_name: None,
                    now_ms: now,
                })
                .await
            {
                Ok(Some(state)) => Ok(RoomCreated {
                    slug: state.slug.clone(),
                    state,
                    created: true,
                }),
                Ok(None) => {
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
                Err(err) => Err(AdmissionError::Store(err)),
            }
        }
        SlugMode::Random => {
            for _ in 0..slugs::CLAIM_MAX_ATTEMPTS {
                let candidate = slugs::generate_random_slug();
                if !slugs::is_valid_slug(&candidate) {
                    continue;
                }
                match store
                    .register_room(RoomRegistration {
                        slug: &candidate,
                        owner_id: &owner_id,
                        owner_kind,
                        permanent: false,
                        display_name: None,
                        now_ms: now,
                    })
                    .await
                {
                    Ok(Some(state)) => {
                        return Ok(RoomCreated {
                            slug: state.slug.clone(),
                            state,
                            created: true,
                        });
                    }
                    Ok(None) => continue,
                    Err(err) => return Err(AdmissionError::Store(err)),
                }
            }
            Err(SlugError::RetriesExhausted.into())
        }
    }
}
