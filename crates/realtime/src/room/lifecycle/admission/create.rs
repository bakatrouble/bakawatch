//! Store-backed room creation for `POST /api/rooms`.
//!
//! Order: the admission decision ([`decide`](super::decide)), the atomic slug
//! claim ([`slugs`](crate::room::lifecycle::slugs)), the owner's anonymous
//! identity (after the claim, so a refused slug never gets a foreign identity
//! row), then the SQL registry row so My Rooms lists the room and the sweeper
//! sees it. Ownership is persisted through
//! [`create_room_state`](bakawatch_schema::room::create_room_state).

use thiserror::Error;

use super::{RejectReason, SlugMode, decide};
use crate::config::WsConfig;
use crate::identity::{IdentityError, store_identity};
use crate::room::lifecycle::slugs::{self, SlugError};
use crate::room::state::now_ms;
use bakawatch_schema::room::caller::Caller;
use bakawatch_schema::room::create_room_state;
use bakawatch_store::room_state::RoomStoreError;
use bakawatch_store::sql::SqlStoreError;
use bakawatch_store::valkey::StoreError;
use bakawatch_store::{RoomRegistration, Store};

/// Errors from [`create_room`].
#[derive(Debug, Error)]
pub enum AdmissionError {
    /// Creation refused; the reason maps to the caller-facing answer.
    #[error("room request rejected: {0}")]
    Rejected(RejectReason),
    /// The underlying Valkey command failed.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// Room record read/write failed.
    #[error(transparent)]
    RoomStore(#[from] RoomStoreError),
    /// The SQL room registry write failed.
    #[error(transparent)]
    Registry(#[from] SqlStoreError),
    /// The owner's identity could not be stored.
    #[error(transparent)]
    Identity(#[from] IdentityError),
}

impl From<SlugError> for AdmissionError {
    fn from(error: SlugError) -> Self {
        match error {
            SlugError::Invalid => Self::Rejected(RejectReason::SlugInvalid),
            SlugError::Taken | SlugError::RetriesExhausted => {
                Self::Rejected(RejectReason::SlugTaken)
            }
            SlugError::Store(error) => Self::Store(error),
            SlugError::Room(error) => Self::RoomStore(error),
        }
    }
}

/// Decide, claim the slug, store the owner identity, and register the room.
/// Returns the claimed (normalized) slug.
///
/// * Custom (account callers): an already-claimed slug is `slug_taken`, and so
///   is a lost claim race. Custom rooms are permanent; anonymous callers never
///   reach this arm (`decide` rejects them first).
/// * Random: [`slugs::claim_random_slug`] generates and retries. Random rooms
///   are temporary: swept after 24 h empty.
/// * The owner is the caller: account user id, or the anonymous `userId`
///   (its secret is stored as a hash, so the owner's first join verifies).
///
/// # Errors
///
/// [`AdmissionError::Rejected`] for refusals; the other variants for store
/// failures (the caller answers those as internal errors).
pub async fn create_room(
    store: &Store,
    caller: &Caller,
    requested_slug: Option<&str>,
    config: &WsConfig,
) -> Result<String, AdmissionError> {
    let slug_mode = decide(caller, requested_slug, config).map_err(AdmissionError::Rejected)?;
    let slug = claim(store, caller, slug_mode).await?;
    // A winner whose record is unreadable (failover between the claim and the
    // read) is refused the same way as a lost race.
    let Some(state) = store.live.get_state(&slug).await? else {
        return Err(AdmissionError::Rejected(RejectReason::SlugTaken));
    };
    if let Caller::Anonymous {
        user_id,
        user_secret,
    } = caller
    {
        store_identity(store, &slug, user_id, user_secret).await?;
    }
    store
        .rooms
        .register_room(RoomRegistration {
            slug: &slug,
            owner_id: &state.owner_id,
            owner_kind: state.owner_kind,
            permanent: state.permanent,
            display_name: state.display_name.as_deref(),
            now_ms: state.owner_updated_at,
        })
        .await?;
    tracing::debug!(
        outcome = "created",
        room = %bakawatch_telemetry::redact::redact("roomId", &slug),
        admission_version = state.room_security.admission_version,
        "room created"
    );
    Ok(slug)
}

/// Claim a slug for the decided mode and write the creation-time state.
async fn claim(
    store: &Store,
    caller: &Caller,
    slug_mode: SlugMode,
) -> Result<String, AdmissionError> {
    let owner_id = caller.user_id().to_owned();
    let owner_kind = caller.owner_kind();
    // Custom slugs are permanent, random slugs temporary. The flag rides
    // inside the claimed JSON so the winner's record reads back with it.
    let state_json = |slug: &str, permanent: bool| {
        let mut state = create_room_state(slug, &owner_id, owner_kind, now_ms());
        state.permanent = permanent;
        serde_json::to_string(&state).map_err(RoomStoreError::from)
    };
    match slug_mode {
        SlugMode::Custom(slug) => {
            if store.live.get_state(&slug).await?.is_some() {
                return Err(AdmissionError::Rejected(RejectReason::SlugTaken));
            }
            let json = state_json(&slug, true)?;
            Ok(slugs::claim_custom_slug(store, &slug, &json).await?)
        }
        SlugMode::Random => {
            Ok(slugs::claim_random_slug(store, |candidate| state_json(candidate, false)).await?)
        }
    }
}
