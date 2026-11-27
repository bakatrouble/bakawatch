//! Store-backed room creation for `POST /api/rooms`.
//!
//! Order: the admission decision ([`decide`](super::decide)), then the atomic
//! slug claim ([`slugs`](crate::room::lifecycle::slugs)). The claim writes the
//! SQL registry row first, so My Rooms lists the room and the sweeper sees
//! it, then the live record. [`finish_claim`] runs after the claim: it reads
//! the winner back and stores the owner's anonymous identity (after the claim,
//! so a refused slug never gets a foreign identity row). Any failure there
//! releases the claim, so the slug is free again and no half-made room stays.
//! Ownership is persisted through
//! [`create_room_state`](bakawatch_schema::room::create_room_state).

use thiserror::Error;

use super::{RejectReason, SlugMode, decide};
use crate::config::WsConfig;
use crate::identity::{IdentityError, store_identity};
use crate::room::lifecycle::slugs::{self, SlugError};
use bakawatch_schema::room::caller::Caller;
use bakawatch_schema::room::create_room_state;
use bakawatch_schema::room::rules::state::now_ms;
use bakawatch_store::Store;
use bakawatch_store::repos::live::RoomStoreError;
use bakawatch_store::valkey::StoreError;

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
        }
    }
}

/// Decide, claim the slug, and finish the creation. Returns the claimed
/// (normalized) slug.
///
/// * Custom (account callers): an already-claimed slug is `slug_taken`, and so
///   is a lost claim race. Custom rooms are permanent; anonymous callers never
///   reach this arm (`decide` rejects them first).
/// * Random: [`slugs::claim_random_slug`] generates and retries. Random rooms
///   are temporary: swept after 24 h empty.
/// * The owner is the caller: account user id, or the anonymous `userId`
///   (its secret is stored as a hash, so the owner's first join verifies).
///
/// A failure after the claim releases it ([`finish_claim`]), so the slug can
/// be claimed again by the same request.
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
    finish_claim(store, caller, &slug).await?;
    Ok(slug)
}

/// The steps after a successful claim: read the winner back and store the
/// owner's identity. Any failure here releases the claim before the error is
/// returned, so the slug is free again and nothing of the room remains.
///
/// # Errors
///
/// The same variants as [`create_room`]; the claim is already released when
/// they are returned.
pub async fn finish_claim(
    store: &Store,
    caller: &Caller,
    slug: &str,
) -> Result<(), AdmissionError> {
    match complete(store, caller, slug).await {
        Ok(()) => Ok(()),
        Err(error) => {
            if let Err(release) = store.live.release_claim(slug).await {
                tracing::error!(
                    room = %bakawatch_telemetry::redact::redact("roomId", slug),
                    error = %release,
                    "room create: claim release failed; the slug may stay claimed"
                );
            }
            Err(error)
        }
    }
}

async fn complete(store: &Store, caller: &Caller, slug: &str) -> Result<(), AdmissionError> {
    // A winner whose record is unreadable (failover between the claim and the
    // read) is refused the same way as a lost race.
    let Some(state) = store.live.get_state(slug).await? else {
        return Err(AdmissionError::Rejected(RejectReason::SlugTaken));
    };
    if let Caller::Anonymous {
        user_id,
        user_secret,
    } = caller
    {
        store_identity(store, slug, user_id, user_secret).await?;
    }
    tracing::debug!(
        outcome = "created",
        room = %bakawatch_telemetry::redact::redact("roomId", slug),
        admission_version = state.room_security.admission_version,
        "room created"
    );
    Ok(())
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
    let make_state = |slug: &str, permanent: bool| {
        let mut state = create_room_state(slug, &owner_id, owner_kind, now_ms());
        // A new room instance: a recreated room under the same slug gets a new id.
        state.instance_id = uuid::Uuid::new_v4();
        state.permanent = permanent;
        state
    };
    match slug_mode {
        SlugMode::Custom(slug) => {
            if store.live.get_state(&slug).await?.is_some() {
                return Err(AdmissionError::Rejected(RejectReason::SlugTaken));
            }
            let state = make_state(&slug, true);
            Ok(slugs::claim_custom_slug(store, &slug, &state).await?)
        }
        SlugMode::Random => {
            Ok(slugs::claim_random_slug(store, |candidate| make_state(candidate, false)).await?)
        }
    }
}
