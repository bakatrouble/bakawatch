//! The playlist REST pipeline: authorize the caller against the room, apply
//! the reducer, persist, fan out, and resolve queued media. The api maps the
//! results to HTTP; the socket commands keep their own path.

use std::fmt::Debug;
use std::future::Future;

use bakasync_domain::caller::Caller;
use bakasync_domain::state::{Role, RoomState, now_ms};
use bakasync_media::resolve::ResolvedMedia;
use bakasync_wire::fanout::FanoutEvent;

use crate::config::WsConfig;
use crate::delete_store::DeleteStore;
use crate::dispatch::join::SessionKind;
use crate::dispatch::snapshot::build_snapshot_value;
use crate::gate::can_mutate;
use crate::hub::RoomHub;
use crate::playlist_cmd::{PlaylistCmdError, PlaylistCtx, apply_resolve_error, apply_resolved};
use crate::playlist_live;
use crate::playlist_preview::PreviewRecord;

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

pub trait PlaylistAuthStore: Sync {
    /// Backend error; any error fails the request (never silent).
    type Error: Debug + Send;
    /// The persisted room record, or `None` when the room is unknown.
    fn load_state(
        &self,
        room_id: &str,
    ) -> impl Future<Output = Result<Option<RoomState>, Self::Error>> + Send;
    /// Whether `secret` verifies against the stored hash for `user_id`.
    fn identity_matches(
        &self,
        room_id: &str,
        user_id: &str,
        secret: &str,
    ) -> impl Future<Output = Result<bool, Self::Error>> + Send;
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
pub async fn authorize_playlist_mutation<R, F>(
    rooms: &R,
    session_actor: F,
    state: &RoomState,
    user_id: Option<&str>,
    user_secret: Option<&str>,
) -> Result<PlaylistAccess, AuthDeny>
where
    R: PlaylistAuthStore,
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
        && !rooms
            .identity_matches(&state.room_id, user_id, user_secret)
            .await
            .map_err(|_| AuthDeny::Internal)?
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

/// The store seam the REST pipeline writes through.
pub trait PlaylistStore: PlaylistAuthStore {
    /// Persist the mutated room record.
    fn save_state(&self, state: &RoomState)
    -> impl Future<Output = Result<(), Self::Error>> + Send;
    /// Load a stored preview record by id (`None` when expired or unknown).
    fn load_preview(
        &self,
        preview_id: &str,
    ) -> impl Future<Output = Result<Option<PreviewRecord>, Self::Error>> + Send;
    /// Run the media resolver for `url` (add/retry follow-up): `Some(Ok(_))`
    /// when the item resolved, `Some(Err(_))` with the failure message when
    /// the resolve failed, `None` when this backend never resolves (the
    /// in-process test fake leaves the item `resolving`, exactly like the WS
    /// Fake backend does).
    fn resolve_media(
        &self,
        serve: &WsConfig,
        url: &str,
        name: Option<&str>,
    ) -> impl Future<Output = Option<Result<ResolvedMedia, String>>> + Send;
}

impl PlaylistAuthStore for bakasync_store::valkey::Store {
    type Error = bakasync_store::valkey::StoreError;

    async fn load_state(&self, room_id: &str) -> Result<Option<RoomState>, Self::Error> {
        DeleteStore::load_state(self, room_id).await
    }

    async fn identity_matches(
        &self,
        room_id: &str,
        user_id: &str,
        secret: &str,
    ) -> Result<bool, Self::Error> {
        DeleteStore::identity_matches(self, room_id, user_id, secret).await
    }
}

impl PlaylistStore for bakasync_store::valkey::Store {
    async fn save_state(&self, state: &RoomState) -> Result<(), Self::Error> {
        self.put_room_state(state).await.map_err(|err| match err {
            bakasync_store::room_state::RoomStoreError::Store(err) => err,
            bakasync_store::room_state::RoomStoreError::Json(_) => {
                bakasync_store::valkey::StoreError::client_msg("corrupt room state")
            }
        })
    }

    async fn load_preview(&self, preview_id: &str) -> Result<Option<PreviewRecord>, Self::Error> {
        use crate::playlist_preview::PreviewStore as _;
        let raw = self
            .get_preview(&bakasync_store::valkey::keys::playlist_preview(preview_id))
            .await
            .map_err(|_| bakasync_store::valkey::StoreError::client_msg("preview store failure"))?;
        raw.map(|json| {
            serde_json::from_str(&json).map_err(|_| {
                bakasync_store::valkey::StoreError::client_msg("corrupt preview record")
            })
        })
        .transpose()
    }

    async fn resolve_media(
        &self,
        serve: &WsConfig,
        url: &str,
        name: Option<&str>,
    ) -> Option<Result<ResolvedMedia, String>> {
        let allow = playlist_live::allowlist(serve);
        Some(
            Box::pin(playlist_live::run_resolver(serve, &allow, url, name))
                .await
                .map_err(|err| err.to_string()),
        )
    }
}

/// Load the room (404/500) and authorize the mutation (403/500). Returns the
/// working state plus the resolved caller.
pub async fn load_and_authorize<R, F>(
    rooms: &R,
    session_actor: F,
    room_id: &str,
    user_id: Option<&str>,
    user_secret: Option<&str>,
) -> Result<(RoomState, PlaylistAccess), PlaylistRestError>
where
    R: PlaylistAuthStore,
    F: Future<Output = Result<Option<Caller>, ()>>,
{
    let state = rooms
        .load_state(room_id)
        .await
        .map_err(|_| PlaylistRestError::Internal)?
        .ok_or(PlaylistRestError::RoomNotFound)?;
    let access =
        authorize_playlist_mutation(rooms, session_actor, &state, user_id, user_secret).await?;
    Ok((state, access))
}

/// Persist `state` (500 on failure) and fan out its `room:snapshot` to the
/// room's sockets — the same fan-out the WS path emits.
pub async fn save_and_fanout<R>(
    rooms: &R,
    hub: Option<&RoomHub>,
    youtube_iframe_default: bool,
    state: &RoomState,
) -> Result<(), PlaylistRestError>
where
    R: PlaylistStore,
{
    rooms
        .save_state(state)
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
#[allow(clippy::too_many_arguments)]
pub async fn finish_resolve<R>(
    rooms: &R,
    hub: Option<&RoomHub>,
    serve: &WsConfig,
    state: &mut RoomState,
    actor_id: &str,
    item_id: &str,
    url: &str,
    name: Option<&str>,
) -> Result<(), PlaylistRestError>
where
    R: PlaylistStore,
{
    if url.trim().is_empty() {
        return Ok(());
    }
    let outcome = rooms.resolve_media(serve, url, name).await;
    let Some(resolved) = outcome else {
        return Ok(());
    };
    let now = now_ms();
    let ctx = PlaylistCtx {
        actor_id: Some(actor_id),
        now_ms: now,
        playlist_limit: serve.room_playlist_limit,
        action_log_limit: serve.room_action_log_limit,
    };
    match resolved {
        Ok(media) => {
            apply_resolved(state, item_id, &media, &ctx)
                .map_err(|_| PlaylistRestError::Internal)?;
        }
        Err(message) => {
            apply_resolve_error(state, item_id, &message, &ctx)
                .map_err(|_| PlaylistRestError::Internal)?;
        }
    }
    save_and_fanout(rooms, hub, serve.youtube_iframe_default, state).await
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
pub async fn load_import_preview<R: PlaylistStore>(
    rooms: &R,
    preview_id: &str,
    room_id: &str,
    caller_id: &str,
) -> Result<crate::playlist_preview::PreviewRecord, PlaylistRestError> {
    let record = match rooms.load_preview(preview_id).await {
        Ok(Some(record)) => record,
        Ok(None) => return Err(PlaylistRestError::PreviewNotFound),
        Err(_) => return Err(PlaylistRestError::Internal),
    };
    if crate::playlist_import::authorize_import(&record, room_id, caller_id).is_err() {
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
pub async fn mutate<R, F, T>(
    rooms: &R,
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
    R: PlaylistStore,
    F: Future<Output = Result<Option<Caller>, ()>>,
{
    let (mut state, access) = load_and_authorize(
        rooms,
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
        rooms,
        mutation.hub,
        mutation.serve.youtube_iframe_default,
        &state,
    )
    .await?;
    if let Some(follow) = follow {
        finish_resolve(
            rooms,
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
/// preview against the room and caller, import, persist, and fan out.
///
/// # Errors
/// [`PlaylistRestError`] for the authorization, preview, or store refusal.
pub async fn import_preview<R, F>(
    rooms: &R,
    mutation: RestMutation<'_, F>,
    room_id: &str,
    identity: RestIdentity<'_>,
    now: i64,
    preview_id: &str,
    entry_ids: &[String],
) -> Result<Mutated<crate::playlist_import::ImportOutcome>, PlaylistRestError>
where
    R: PlaylistStore,
    F: Future<Output = Result<Option<Caller>, ()>>,
{
    let (mut state, access) = load_and_authorize(
        rooms,
        mutation.session_actor,
        room_id,
        identity.user_id,
        identity.user_secret,
    )
    .await?;
    let actor = access.caller.user_id().to_owned();
    let record = load_import_preview(rooms, preview_id, room_id, &actor).await?;
    let ctx = PlaylistCtx {
        actor_id: Some(&actor),
        now_ms: now,
        playlist_limit: mutation.serve.room_playlist_limit,
        action_log_limit: mutation.serve.room_action_log_limit,
    };
    let allow = playlist_live::allowlist(mutation.serve);
    let outcome = crate::playlist_import::import_entries(
        &mut state,
        &record,
        entry_ids,
        &ctx,
        &bakasync_media::proxy::SystemDns,
        &allow,
    );
    save_and_fanout(
        rooms,
        mutation.hub,
        mutation.serve.youtube_iframe_default,
        &state,
    )
    .await?;
    Ok(Mutated {
        state,
        actor,
        value: outcome,
    })
}
