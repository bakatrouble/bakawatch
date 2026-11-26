//! A resolver outcome after the mint, split in two so the room write stays
//! synchronous: [`prepare_outcome`] mints (async, touches no room record)
//! before the fenced write, and [`apply_prepared`] applies the result to the
//! record that write re-read under the CAS.

use crate::playlist::cmd::{PlaylistCmdError, PlaylistCtx, apply_resolve_error, apply_resolved};
use crate::resolve::mint::{MintTarget, mint_resolved};
use bakawatch_egress::guard::DnsLookup;
use bakawatch_media::model::{ResolveFailure, ResolvedMedia};
use bakawatch_schema::room::RoomState;
use bakawatch_store::Store;

/// A resolver outcome after the mint, ready to apply to a room record.
/// Built by [`prepare_outcome`] outside any room write, applied by
/// [`apply_prepared`] inside the fenced update.
#[derive(Debug)]
pub enum PreparedOutcome {
    /// The resolve succeeded and every URL is minted.
    Resolved(Box<ResolvedMedia>),
    /// The mint failed: the item takes the error and loses its playable URL.
    MintFailed(String),
    /// The resolver failed.
    Failed(String),
}

/// Mint a resolver outcome (relay plans get proxy URLs). Async, but it does
/// not touch the room record: callers run it before the fenced write.
pub async fn prepare_outcome<D>(
    store: &Store,
    dns: &D,
    outcome: Result<ResolvedMedia, ResolveFailure>,
    target: &MintTarget<'_>,
) -> PreparedOutcome
where
    D: DnsLookup,
{
    match outcome {
        Ok(media) => match mint_resolved(store, dns, media, target).await {
            Ok(minted) => PreparedOutcome::Resolved(Box::new(minted)),
            Err(message) => PreparedOutcome::MintFailed(message),
        },
        Err(failure) => PreparedOutcome::Failed(failure.to_string()),
    }
}

/// Apply a prepared outcome to `item_id` of `state`. Pure: the caller runs
/// it inside the CAS closure on the freshly loaded record.
///
/// # Errors
/// [`PlaylistCmdError`] when the item is gone or the outcome is refused.
pub fn apply_prepared(
    state: &mut RoomState,
    item_id: &str,
    prepared: &PreparedOutcome,
    ctx: &PlaylistCtx<'_>,
) -> Result<(), PlaylistCmdError> {
    match prepared {
        PreparedOutcome::Resolved(minted) => apply_resolved(state, item_id, minted, ctx),
        PreparedOutcome::MintFailed(message) => {
            if let Some(item) = state.playlist.iter_mut().find(|i| i.id == item_id) {
                item.playable_url.clear();
            }
            apply_resolve_error(state, item_id, message, ctx)
        }
        PreparedOutcome::Failed(message) => apply_resolve_error(state, item_id, message, ctx),
    }
}
