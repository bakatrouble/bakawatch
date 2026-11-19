//! Proxy-token mint for resolved relay playlist items (S05, PLAN §2.2).
//!
//! The T19 resolver returns relay plans with raw upstream URLs. Minting runs
//! through the T20 path ([`mint_or_reuse`]: SSRF-gated, deduped by URL, 7 d
//! sliding TTL, room + item context) and the item `playableUrl` becomes the
//! same-origin `/api/media/proxy/{token}` URL; `sourceUrl` keeps the
//! original. Direct plans keep their direct URL. YouTube timedtext caption
//! tracks (no CORS headers; browsers refuse them cross-origin) are minted
//! the same way via [`mint_caption_tracks`]; a failed caption mint drops
//! that track, never the item. Other caption tracks stay raw.
//!
//! A mint failure marks the item `error` with the mint message and clears
//! `playableUrl`, so a raw (possibly private) upstream URL never lands on
//! the item. Paired-HLS masters mint each child URI first (SSRF-gated,
//! deduped) so the synthetic body carries only same-origin proxy URLs — a
//! blocked child is dropped with a comment line (same rule as T21), never
//! passed raw — then mint one synthetic token for the rewritten master.
//!
//! Wiring: add/retry via `playlist_live`, reclaim via
//! [`handle_abandoned_resolve_with_mint`]; imports resolve lazily through the
//! same paths.

use std::future::Future;

use super::playlist_cmd::{PlaylistCmdError, PlaylistCtx, apply_resolve_error, apply_resolved};
use super::playlist_reclaim::{ReclaimRoomStore, handle_abandoned_resolve};
use super::state::RoomState;
use crate::config::ServeConfig;
use crate::media::proxy::mint::{
    mint_or_reuse, mint_synthetic_playlist, rewrite_paired_master_body,
};
use crate::media::proxy::store::TokenStore;
use crate::media::proxy::token::MintMeta;
use crate::media::resolve::captions::is_youtube_timedtext_url;
use crate::media::resolve::{PlaybackMode, ResolveFailure, ResolvedMedia, TextTrack};
use crate::media::url_safety::AllowList;
use crate::media::url_safety::dns::DnsLookup;
use crate::media::ytdlp::reclaim::ReclaimDecision;

/// Same-origin proxy path prefix (mirrors the axum route).
pub const PROXY_PATH_PREFIX: &str = "/api/media/proxy/";

/// Same-origin proxy URL for a minted token.
#[must_use]
pub fn proxy_url(token: &str) -> String {
    format!("{PROXY_PATH_PREFIX}{token}")
}

/// Who a proxy token is minted for, plus the SSRF gate inputs. Bundles the
/// mint call sites so no function grows past the argument-count lint.
pub struct MintTarget<'a> {
    /// Owning room, stored in the token payload.
    pub room_id: String,
    /// Playlist item, stored in the token payload.
    pub item_id: String,
    /// `PROXY_ALLOW_PRIVATE_HOSTS` exemptions for the SSRF gate.
    pub allow: &'a AllowList,
    /// Mint time, unix millis.
    pub now_ms: u64,
}

/// Mint the playable URL for one resolved item. Direct plans keep the raw
/// URL; relay plans mint through T20 with room + item context. `Err` carries
/// the mint failure message, for `ingestError`.
pub async fn mint_playable_url<S, D>(
    store: &S,
    dns: &D,
    media: &ResolvedMedia,
    target: &MintTarget<'_>,
) -> Result<String, String>
where
    S: TokenStore,
    D: DnsLookup,
{
    if !matches!(media.playback_mode, PlaybackMode::Relay) {
        return Ok(media.playable_url.clone());
    }
    let meta = MintMeta {
        playlist_body: None,
        referer: None,
        user_agent: None,
        room_id: Some(target.room_id.clone()),
        media_id: Some(target.item_id.clone()),
    };
    let token = match &media.paired_hls {
        Some(paired) => {
            let rewritten = rewrite_paired_master_body(
                store,
                dns,
                target.allow,
                &paired.master_playlist,
                MintMeta {
                    playlist_body: None,
                    referer: None,
                    user_agent: None,
                    room_id: Some(target.room_id.clone()),
                    media_id: Some(target.item_id.clone()),
                },
                target.now_ms,
            )
            .await
            .map_err(|e| e.to_string())?;
            mint_synthetic_playlist(
                store,
                dns,
                target.allow,
                rewritten,
                &media.playable_url,
                meta,
                target.now_ms,
            )
            .await
            .map_err(|e| e.to_string())?
        }
        None => mint_or_reuse(
            store,
            dns,
            target.allow,
            &media.playable_url,
            meta,
            target.now_ms,
        )
        .await
        .map_err(|e| e.to_string())?,
    };
    Ok(proxy_url(&token))
}

/// Mint YouTube timedtext caption tracks through the same-origin proxy.
///
/// `youtube.com/api/timedtext` serves no CORS headers, so browsers refuse
/// the raw upstream URL. Each timedtext track is minted through T20
/// ([`mint_or_reuse`]: SSRF-gated, deduped, room + item context) and its
/// `src` becomes the same-origin `/api/media/proxy/{token}` URL with
/// `needs_mint` cleared. A track whose mint fails is dropped (warning
/// logged) — captions are best-effort, and a raw cross-origin URL must
/// never take its place. Non-YouTube tracks keep their raw `src` untouched.
pub async fn mint_caption_tracks<S, D>(
    store: &S,
    dns: &D,
    tracks: Vec<TextTrack>,
    target: &MintTarget<'_>,
) -> Vec<TextTrack>
where
    S: TokenStore,
    D: DnsLookup,
{
    let mut out = Vec::with_capacity(tracks.len());
    for mut track in tracks {
        if !is_youtube_timedtext_url(&track.src) {
            out.push(track);
            continue;
        }
        let meta = MintMeta {
            playlist_body: None,
            referer: None,
            user_agent: None,
            room_id: Some(target.room_id.clone()),
            media_id: Some(target.item_id.clone()),
        };
        match mint_or_reuse(store, dns, target.allow, &track.src, meta, target.now_ms).await {
            Ok(token) => {
                track.src = proxy_url(&token);
                track.needs_mint = false;
                out.push(track);
            }
            Err(e) => {
                tracing::warn!(src = %track.src, error = %e, "caption track mint failed; dropping track");
            }
        }
    }
    out
}

/// Apply a resolver outcome to `item_id`, minting relay plans first (see
/// module docs). Pure state mutation + revision bump; persisting stays with
/// the caller.
pub async fn finalize_resolve<S, D>(
    state: &mut RoomState,
    store: &S,
    dns: &D,
    outcome: Result<ResolvedMedia, ResolveFailure>,
    ctx: &PlaylistCtx<'_>,
    target: &MintTarget<'_>,
) -> Result<(), PlaylistCmdError>
where
    S: TokenStore,
    D: DnsLookup,
{
    match outcome {
        Ok(media) => match mint_playable_url(store, dns, &media, target).await {
            Ok(playable) => {
                let mut minted = media;
                minted.playable_url = playable;
                minted.text_tracks =
                    mint_caption_tracks(store, dns, minted.text_tracks, target).await;
                apply_resolved(state, &target.item_id, &minted, ctx)
            }
            Err(message) => {
                if let Some(item) = state.playlist.iter_mut().find(|i| i.id == target.item_id) {
                    item.playable_url.clear();
                }
                apply_resolve_error(state, &target.item_id, &message, ctx)
            }
        },
        Err(failure) => apply_resolve_error(state, &target.item_id, &failure.to_string(), ctx),
    }
}

/// Reclaim wrapper: the T19 `resolve` outcome is minted (room + item
/// context) before [`handle_abandoned_resolve`] applies it. A mint failure
/// maps to [`ResolveFailure::MetadataFailed`], which the reclaim pass marks
/// `error` fail-closed — the raw URL never lands on the item.
pub async fn handle_abandoned_resolve_with_mint<R, S, D, F, Fut>(
    rooms: &R,
    tokens: &S,
    dns: &D,
    serve: &ServeConfig,
    target: MintTarget<'_>,
    resolve: F,
) -> ReclaimDecision
where
    R: ReclaimRoomStore + Sync,
    S: TokenStore,
    D: DnsLookup + Sync,
    F: FnOnce(String, Option<String>) -> Fut + Send,
    Fut: Future<Output = Result<ResolvedMedia, ResolveFailure>> + Send,
{
    let MintTarget {
        room_id,
        item_id,
        allow,
        now_ms,
    } = target;
    let room = room_id.clone();
    let item = item_id.clone();
    handle_abandoned_resolve(rooms, serve, room_id, item_id, |url, name| async move {
        let media = resolve(url, name).await?;
        let target = MintTarget {
            room_id: room.clone(),
            item_id: item.clone(),
            allow,
            now_ms,
        };
        match mint_playable_url(tokens, dns, &media, &target).await {
            Ok(playable) => {
                let mut minted = media;
                minted.playable_url = playable;
                minted.text_tracks =
                    mint_caption_tracks(tokens, dns, minted.text_tracks, &target).await;
                Ok(minted)
            }
            Err(message) => Err(ResolveFailure::MetadataFailed(format!(
                "proxy mint failed: {message}"
            ))),
        }
    })
    .await
}

#[cfg(test)]
mod tests;
