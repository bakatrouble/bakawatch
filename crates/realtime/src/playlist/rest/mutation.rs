use std::future::Future;

use bakawatch_schema::room::RoomState;
use bakawatch_schema::room::caller::Caller;

use crate::config::WsConfig;
use crate::hub::RoomHub;
use crate::playlist::cmd::{PlaylistCmdError, PlaylistCtx};
use crate::resolve::live;
use bakawatch_store::Store;

use super::PlaylistRestError;
use super::auth::load_and_authorize;
use super::persist::{
    finish_resolve, load_import_preview, mutate_error, update_and_fanout, update_error,
};

/// The per-request side of a REST mutation: where to persist and fan out, the
/// engine config, and how to read the session's account.
pub struct RestMutation<'a, F> {
    /// The live engine (fan-out target); `None` when no sockets are served.
    pub hub: Option<&'a RoomHub>,
    /// Engine config (limits, allow list, YouTube default).
    pub serve: &'a WsConfig,
    /// The session's account, resolved after the room lookup.
    pub session_actor: F,
}

/// The identity a body may carry for anonymous callers.
#[derive(Clone, Copy, Debug, Default)]
pub struct RestIdentity<'a> {
    /// Anonymous user id.
    pub user_id: Option<&'a str>,
    /// Anonymous user secret.
    pub user_secret: Option<&'a str>,
}

/// A media resolve to run after the first save (add and retry).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FollowUp {
    /// The item to resolve.
    pub item_id: String,
    /// Its source URL.
    pub url: String,
    /// Its name, when set.
    pub name: Option<String>,
}

/// The queue head to resolve right after an import: imported items are lazy,
/// but the head plays next, so its first play is now. `None` for an empty
/// queue and for a head that is not a lazy remote item (ready, failed, or a
/// local file still waiting for its provider).
#[must_use]
pub fn head_follow_up(state: &RoomState) -> Option<FollowUp> {
    let head = state.playlist.first()?;
    head.is_lazy_remote().then(|| FollowUp {
        item_id: head.id.clone(),
        url: head.source_url.clone(),
        name: (!head.name.trim().is_empty()).then(|| head.name.clone()),
    })
}

/// A committed mutation: the stored room, the acting caller, and the op's value.
#[derive(Debug)]
pub struct Mutated<T> {
    /// The room after the mutation (and any resolve).
    pub state: RoomState,
    /// The acting caller's user id.
    pub actor: String,
    /// What the op returned.
    pub value: T,
}

/// Authorize, apply `op`, persist and fan out, then run the follow-up resolve.
///
/// `op` gets the room, the reducer context, and the actor id. It returns its
/// value and an optional [`FollowUp`]. Errors map to [`PlaylistRestError`].
///
/// # Errors
/// [`PlaylistRestError`] for the authorization, reducer, or store refusal.
pub async fn mutate<F, T>(
    store: &Store,
    mutation: RestMutation<'_, F>,
    room_id: &str,
    identity: RestIdentity<'_>,
    now: i64,
    mut op: impl FnMut(
        &mut RoomState,
        &PlaylistCtx<'_>,
        &str,
    ) -> Result<(T, Option<FollowUp>), PlaylistCmdError>,
) -> Result<Mutated<T>, PlaylistRestError>
where
    F: Future<Output = Result<Option<Caller>, ()>>,
{
    // Authorization reads the room once; the write below re-reads it under
    // the CAS, so `op` always runs on the latest record.
    let (_, access) = load_and_authorize(
        store,
        mutation.session_actor,
        room_id,
        identity.user_id,
        identity.user_secret,
    )
    .await?;
    let actor = access.caller.user_id().to_owned();
    let (state, (value, follow)) = update_and_fanout(
        store,
        mutation.hub,
        room_id,
        mutation.serve.youtube_iframe_default,
        |state: &mut RoomState| {
            let ctx = PlaylistCtx {
                actor_id: Some(&actor),
                now_ms: now,
                playlist_limit: mutation.serve.room_playlist_limit,
                action_log_limit: mutation.serve.room_action_log_limit,
            };
            op(state, &ctx, &actor)
        },
    )
    .await
    .map_err(mutate_error)?;
    let state = match follow {
        Some(follow) => finish_resolve(
            store,
            mutation.hub,
            mutation.serve,
            room_id,
            &actor,
            &follow.item_id,
            &follow.url,
            follow.name.as_deref(),
        )
        .await?
        .unwrap_or(state),
        None => state,
    };
    Ok(Mutated {
        state,
        actor,
        value,
    })
}

/// Import entries of a stored preview into the room: authorize, check the
/// preview against the room and caller, import, persist, and fan out. The
/// queue head resolves right after the save — it is the item that plays
/// next, so its first play is now; every other imported entry is handed to
/// the process-wide paced resolve queue (SYNC-281), so a season or series
/// import resolves in the background instead of waiting for playback to
/// reach each entry. A backend with no hub (tests) leaves them lazy, same as
/// before.
///
/// # Errors
/// [`PlaylistRestError`] for the authorization, preview, or store refusal.
pub async fn import_preview<F>(
    store: &Store,
    mutation: RestMutation<'_, F>,
    room_id: &str,
    identity: RestIdentity<'_>,
    now: i64,
    preview_id: &str,
    entry_ids: &[String],
) -> Result<Mutated<crate::playlist::import::ImportOutcome>, PlaylistRestError>
where
    F: Future<Output = Result<Option<Caller>, ()>>,
{
    let (_, access) = load_and_authorize(
        store,
        mutation.session_actor,
        room_id,
        identity.user_id,
        identity.user_secret,
    )
    .await?;
    let actor = access.caller.user_id().to_owned();
    let record = load_import_preview(store, preview_id, room_id, &actor).await?;
    let ctx = PlaylistCtx {
        actor_id: Some(&actor),
        now_ms: now,
        playlist_limit: mutation.serve.room_playlist_limit,
        action_log_limit: mutation.serve.room_action_log_limit,
    };
    let allow = live::allowlist(mutation.serve);
    let (mut state, outcome) = update_and_fanout(
        store,
        mutation.hub,
        room_id,
        mutation.serve.youtube_iframe_default,
        |state: &mut RoomState| {
            Ok::<_, std::convert::Infallible>(crate::playlist::import::import_entries(
                state,
                &record,
                entry_ids,
                &ctx,
                &bakawatch_egress::dns::SystemDns,
                &allow,
            ))
        },
    )
    .await
    .map_err(|error| update_error(&error))?;
    if let Some(follow) = head_follow_up(&state)
        && let Some(resolved) = finish_resolve(
            store,
            mutation.hub,
            mutation.serve,
            room_id,
            &actor,
            &follow.item_id,
            &follow.url,
            follow.name.as_deref(),
        )
        .await?
    {
        state = resolved;
    }
    if let Some(hub) = mutation.hub {
        // The head (if any) just resolved above and is no longer lazy, so
        // this only reaches the entries the import left `resolving`. The
        // queue's own lease (N02, in resolve_item_once) makes a later
        // advance onto one of these race-safe: whichever side runs first
        // resolves it, the other sees it already settled and skips.
        for item in state.playlist.iter().filter(|item| item.is_lazy_remote()) {
            hub.resolve_queue()
                .enqueue(crate::hub::playlist::ResolveJob {
                    store: store.clone(),
                    fanout: hub.fanout().clone(),
                    serve: mutation.serve.clone(),
                    room: room_id.to_owned(),
                    actor: Some(actor.clone()),
                    item_id: item.id.clone(),
                });
        }
    }
    Ok(Mutated {
        state,
        actor,
        value: outcome,
    })
}
