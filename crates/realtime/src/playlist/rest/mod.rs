//! The playlist REST pipeline: authorize the caller against the room, apply
//! the reducer, persist, fan out, and resolve queued media. The api maps the
//! results to HTTP; the socket commands keep their own path.

use std::fmt::Debug;
use std::future::Future;

use crate::room::state::now_ms;
use bakawatch_schema::room::caller::Caller;
use bakawatch_schema::room::{Role, RoomState};
use bakawatch_schema::shared::FanoutEvent;

use crate::config::WsConfig;
use crate::dispatch::join::SessionKind;
use crate::dispatch::snapshot::build_snapshot_value;
use crate::hub::RoomHub;
use crate::playlist::cmd::{PlaylistCmdError, PlaylistCtx, apply_resolve_error};
use crate::resolve::live;
use crate::resolve::mint::{MintTarget, finalize_resolve};
use crate::room::gate::can_mutate;
use bakawatch_egress::dns::SystemDns;
use bakawatch_store::Store;

/// Why a playlist REST request was refused or failed.
#[derive(Debug)]
pub enum PlaylistRestError {
    /// The body or a field is not acceptable.
    InvalidPayload,
    /// No such room.
    RoomNotFound,
    /// No such playlist item.
    ItemNotFound,
    /// No such preview.
    PreviewNotFound,
    /// The room playlist is full.
    PlaylistLimit,
    /// The pasted link names a Jellyfin series or season: it imports through
    /// the playlist preview, not as one item.
    PreviewRequired,
    /// The URL was refused by the SSRF gate (the reason is public).
    Ssrf(String),
    /// The caller may not do this; the detail says why.
    Unauthorized(&'static str),
    /// A store or session failure.
    Internal,
}

impl From<AuthDeny> for PlaylistRestError {
    fn from(deny: AuthDeny) -> Self {
        match deny {
            AuthDeny::Internal => Self::Internal,
            AuthDeny::Unauthorized(detail) => Self::Unauthorized(detail),
        }
    }
}

impl From<&PlaylistCmdError> for PlaylistRestError {
    fn from(error: &PlaylistCmdError) -> Self {
        match error {
            PlaylistCmdError::Limit => Self::PlaylistLimit,
            PlaylistCmdError::Ssrf(reason) => Self::Ssrf(reason.clone()),
            PlaylistCmdError::NotFound => Self::ItemNotFound,
            PlaylistCmdError::Unauthorized => {
                Self::Unauthorized("owner or moderator role required for playlist mutations")
            }
            PlaylistCmdError::OutOfRange | PlaylistCmdError::BadPayload => Self::InvalidPayload,
            PlaylistCmdError::SelectLocked => {
                Self::Unauthorized("row clicks never switch the playing item")
            }
        }
    }
}

/// Resolved caller plus room role for one playlist mutation request.
#[derive(Debug)]
pub struct PlaylistAccess {
    /// Who is asking (session account or verified anonymous pair).
    pub caller: Caller,
    /// The caller's room role (owner by id match, else stored participant
    /// role, else the room's default join role).
    pub role: Role,
}

/// Why [`authorize_playlist_mutation`] refused: the small error value the
/// REST handlers render as an RFC 9457 problem (a `Result<_, Response>`
/// would trip `result_large_err`: `Response` is ≥128 bytes).
#[derive(Debug, PartialEq, Eq)]
pub enum AuthDeny {
    /// The store failed; handlers answer `500 internal_error`.
    Internal,
    /// The caller may not mutate; handlers answer `403 unauthorized` with
    /// this detail.
    Unauthorized(&'static str),
}

fn denied(detail: &'static str) -> AuthDeny {
    AuthDeny::Unauthorized(detail)
}

/// Authorize one playlist mutation against `state`.
///
/// Resolution order mirrors the room-deletion REST path: the session account
/// wins when present, otherwise the body pair must be non-blank. Anonymous
/// pairs verify against the stored hash (fail-closed); unknown rooms are the
/// caller's problem to report, so this takes the already-loaded `state` and
/// only answers auth questions. Guests (and outsiders, who read as the
/// default join role) get `403 unauthorized`; store failures get `500
/// internal_error`.
pub async fn authorize_playlist_mutation<F>(
    store: &Store,
    session_actor: F,
    state: &RoomState,
    user_id: Option<&str>,
    user_secret: Option<&str>,
) -> Result<PlaylistAccess, AuthDeny>
where
    F: Future<Output = Result<Option<Caller>, ()>>,
{
    let account = session_actor.await.map_err(|()| AuthDeny::Internal)?;
    let actor: Caller = match account {
        Some(caller) => caller,
        None => match (user_id, user_secret) {
            (Some(id), Some(secret)) if !id.trim().is_empty() && !secret.is_empty() => {
                Caller::Anonymous {
                    user_id: id.to_owned(),
                    user_secret: secret.to_owned(),
                }
            }
            _ => {
                return Err(denied(
                    "authentication required: log in or provide the anonymous identity pair",
                ));
            }
        },
    };
    // Anonymous callers prove the pair against the stored hash (T06), the
    // same check the room-deletion path runs for anonymous owners — but for
    // every participant here, not just the owner. First-seen identities are
    // minted by `room:join`; REST only verifies, never stores.
    if let Caller::Anonymous {
        user_id,
        user_secret,
    } = &actor
        && !{
            let hash = store
                .live
                .identity_hash(&state.room_id, user_id)
                .await
                .map_err(|_| AuthDeny::Internal)?;
            crate::identity::stored_identity_matches(hash.as_deref(), user_secret)
        }
    {
        return Err(denied("anonymous identity does not match this room"));
    }
    // Room role: owner by id match, else the stored participant row the join
    // and role-update paths persist, else the room's default join role (what
    // a joined socket without a stored row would gate as). The final call is
    // the shared gate decision, not a copy of it.
    let role = if actor.user_id() == state.owner_id {
        Role::Owner
    } else {
        state
            .participants
            .get(actor.user_id())
            .map_or(state.room_security.default_join_role, |participant| {
                participant.role
            })
    };
    if !can_mutate(SessionKind::Room, role) {
        return Err(denied(
            "owner or moderator role required for playlist mutations",
        ));
    }
    Ok(PlaylistAccess {
        caller: actor,
        role,
    })
}

/// Load the room (404/500) and authorize the mutation (403/500). Returns the
/// working state plus the resolved caller.
pub async fn load_and_authorize<F>(
    store: &Store,
    session_actor: F,
    room_id: &str,
    user_id: Option<&str>,
    user_secret: Option<&str>,
) -> Result<(RoomState, PlaylistAccess), PlaylistRestError>
where
    F: Future<Output = Result<Option<Caller>, ()>>,
{
    let state = store
        .live
        .get_state(room_id)
        .await
        .map_err(|_| PlaylistRestError::Internal)?
        .ok_or(PlaylistRestError::RoomNotFound)?;
    let access =
        authorize_playlist_mutation(store, session_actor, &state, user_id, user_secret).await?;
    Ok((state, access))
}

/// Persist `state` (500 on failure) and fan out its `room:snapshot` to the
/// room's sockets — the same fan-out the WS path emits.
pub async fn save_and_fanout(
    store: &Store,
    hub: Option<&RoomHub>,
    youtube_iframe_default: bool,
    state: &RoomState,
) -> Result<(), PlaylistRestError> {
    store
        .live
        .put_state(state)
        .await
        .map_err(|_| PlaylistRestError::Internal)?;
    if let Some(hub) = hub {
        hub.fanout().publish(FanoutEvent::room(
            &state.room_id,
            build_snapshot_value(state, youtube_iframe_default),
        ));
    }
    Ok(())
}

/// Run the resolver follow-up for an add/retry item the sync op left
/// `resolving`: resolve, apply the outcome to `state`, persist, and fan out.
/// A backend without a resolver (tests) leaves the item `resolving`. A retry
/// on an item with no source URL (local files) skips the run: the item stays
/// `resolving` until the provider publishes `local-media:ready`.
#[allow(
    clippy::too_many_arguments,
    reason = "resolve finisher takes each side effect as its own input"
)]
pub async fn finish_resolve(
    store: &Store,
    hub: Option<&RoomHub>,
    serve: &WsConfig,
    state: &mut RoomState,
    actor_id: &str,
    item_id: &str,
    url: &str,
    name: Option<&str>,
) -> Result<(), PlaylistRestError> {
    if url.trim().is_empty() {
        return Ok(());
    }
    let allow = live::allowlist(serve);
    let outcome = Box::pin(live::run_resolver(serve, &allow, url, name)).await;
    let now = now_ms();
    let ctx = PlaylistCtx {
        actor_id: Some(actor_id),
        now_ms: now,
        playlist_limit: serve.room_playlist_limit,
        action_log_limit: serve.room_action_log_limit,
    };
    // Same mint-then-apply step as the WebSocket and first-play paths: relay
    // plans get same-origin proxy URLs before the item is stored.
    let target = MintTarget {
        room_id: state.room_id.clone(),
        item_id: item_id.to_owned(),
        allow: &allow,
        now_ms: u64::try_from(now).unwrap_or(0),
    };
    match outcome {
        Ok(media) => finalize_resolve(state, store, &SystemDns, Ok(media), &ctx, &target)
            .await
            .map_err(|_| PlaylistRestError::Internal)?,
        Err(failure) => apply_resolve_error(state, item_id, &failure.to_string(), &ctx)
            .map_err(|_| PlaylistRestError::Internal)?,
    }
    save_and_fanout(store, hub, serve.youtube_iframe_default, state).await
}

#[cfg(test)]
mod tests;

/// Load the preview an import names, checked against the room and caller it
/// was taken for.
///
/// # Errors
/// [`PlaylistRestError::PreviewNotFound`] when no such preview exists,
/// [`PlaylistRestError::Unauthorized`] when it belongs to another room or
/// caller, and [`PlaylistRestError::Internal`] on a store failure.
pub async fn load_import_preview(
    store: &Store,
    preview_id: &str,
    room_id: &str,
    caller_id: &str,
) -> Result<crate::playlist::preview::PreviewRecord, PlaylistRestError> {
    let raw = store
        .live
        .preview_json(preview_id)
        .await
        .map_err(|_| PlaylistRestError::Internal)?;
    let record = match raw {
        Some(json) => serde_json::from_str(&json).map_err(|_| PlaylistRestError::Internal)?,
        None => return Err(PlaylistRestError::PreviewNotFound),
    };
    if crate::playlist::import::authorize_import(&record, room_id, caller_id).is_err() {
        return Err(PlaylistRestError::Unauthorized(
            "preview belongs to another room or caller",
        ));
    }
    Ok(record)
}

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
    op: impl FnOnce(
        &mut RoomState,
        &PlaylistCtx<'_>,
        &str,
    ) -> Result<(T, Option<FollowUp>), PlaylistCmdError>,
) -> Result<Mutated<T>, PlaylistRestError>
where
    F: Future<Output = Result<Option<Caller>, ()>>,
{
    let (mut state, access) = load_and_authorize(
        store,
        mutation.session_actor,
        room_id,
        identity.user_id,
        identity.user_secret,
    )
    .await?;
    let actor = access.caller.user_id().to_owned();
    let ctx = PlaylistCtx {
        actor_id: Some(&actor),
        now_ms: now,
        playlist_limit: mutation.serve.room_playlist_limit,
        action_log_limit: mutation.serve.room_action_log_limit,
    };
    let (value, follow) = op(&mut state, &ctx, &actor).map_err(|e| PlaylistRestError::from(&e))?;
    save_and_fanout(
        store,
        mutation.hub,
        mutation.serve.youtube_iframe_default,
        &state,
    )
    .await?;
    if let Some(follow) = follow {
        finish_resolve(
            store,
            mutation.hub,
            mutation.serve,
            &mut state,
            &actor,
            &follow.item_id,
            &follow.url,
            follow.name.as_deref(),
        )
        .await?;
    }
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
    let (mut state, access) = load_and_authorize(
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
    let outcome = crate::playlist::import::import_entries(
        &mut state,
        &record,
        entry_ids,
        &ctx,
        &bakawatch_egress::dns::SystemDns,
        &allow,
    );
    save_and_fanout(
        store,
        mutation.hub,
        mutation.serve.youtube_iframe_default,
        &state,
    )
    .await?;
    if let Some(follow) = head_follow_up(&state) {
        finish_resolve(
            store,
            mutation.hub,
            mutation.serve,
            &mut state,
            &actor,
            &follow.item_id,
            &follow.url,
            follow.name.as_deref(),
        )
        .await?;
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
