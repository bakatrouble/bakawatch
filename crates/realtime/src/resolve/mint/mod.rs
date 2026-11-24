//! Proxy-token mint for resolved relay playlist items (S05).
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
//! Wiring: add/retry via `resolve::live`, reclaim via
//! [`handle_abandoned_resolve_with_mint`]; imports resolve lazily through the
//! same paths.

use std::future::Future;

use crate::config::WsConfig;
use crate::playlist::cmd::{PlaylistCmdError, PlaylistCtx, apply_resolve_error, apply_resolved};
use crate::resolve::reclaim::handle_abandoned_resolve;
use bakawatch_egress::guard::{AllowList, DnsLookup};
use bakawatch_media::model::{
    AudioTrack, ResolveFailure, ResolvedMedia, TextTrack, carries_api_key, is_youtube_timedtext_url,
};
use bakawatch_media::proxy::mint::{
    mint_or_reuse, mint_synthetic_playlist, rewrite_paired_master_body,
};
use bakawatch_schema::room::RoomState;
use bakawatch_schema::shared::PlaybackMode;
use bakawatch_store::Store;
use bakawatch_store::leases::ReclaimDecision;
use bakawatch_store::tokens::{MintMeta, proxy_url};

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
pub async fn mint_playable_url<D>(
    store: &Store,
    dns: &D,
    media: &ResolvedMedia,
    target: &MintTarget<'_>,
) -> Result<String, String>
where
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

/// Mint caption tracks through the same-origin proxy.
///
/// Two kinds of `src` are minted: YouTube timedtext URLs (no CORS headers,
/// browsers refuse the raw URL) and any URL that carries a server API key
/// (Jellyfin subtitles, which must never reach a browser). Each is minted
/// through T20 ([`mint_or_reuse`]: SSRF-gated, deduped, room + item context)
/// and its `src` becomes the same-origin `/api/media/proxy/{token}` URL with
/// `needs_mint` cleared. A track whose mint fails is dropped (warning
/// logged, without the URL) — tracks are best-effort, and a raw URL must
/// never take its place. Other tracks keep their raw `src` untouched.
pub async fn mint_caption_tracks<D>(
    store: &Store,
    dns: &D,
    tracks: Vec<TextTrack>,
    target: &MintTarget<'_>,
) -> Vec<TextTrack>
where
    D: DnsLookup,
{
    let mut out = Vec::with_capacity(tracks.len());
    for mut track in tracks {
        if !must_mint(&track.src) {
            out.push(track);
            continue;
        }
        match mint_track_src(store, dns, target, &track.src).await {
            Ok(src) => {
                track.src = src;
                track.needs_mint = false;
                out.push(track);
            }
            Err(e) => {
                tracing::warn!(error = %e, "caption track mint failed; dropping track");
            }
        }
    }
    out
}

/// Mint the per-track audio sources (Jellyfin: one transcoded master per
/// audio stream). Best-effort like the caption tracks: a failed mint drops
/// that audio track, never a raw URL. Renditions without a source (yt-dlp)
/// pass through unchanged.
pub async fn mint_audio_tracks<D>(
    store: &Store,
    dns: &D,
    tracks: Vec<AudioTrack>,
    target: &MintTarget<'_>,
) -> Vec<AudioTrack>
where
    D: DnsLookup,
{
    let mut out = Vec::with_capacity(tracks.len());
    for mut track in tracks {
        let Some(raw) = track.src.clone() else {
            out.push(track);
            continue;
        };
        if !carries_api_key(&raw) {
            out.push(track);
            continue;
        }
        match mint_track_src(store, dns, target, &raw).await {
            Ok(src) => {
                track.src = Some(src);
                out.push(track);
            }
            Err(e) => {
                tracing::warn!(error = %e, "audio track mint failed; dropping track");
            }
        }
    }
    out
}

/// True for a caption `src` that must be minted before it is stored.
fn must_mint(src: &str) -> bool {
    is_youtube_timedtext_url(src) || carries_api_key(src)
}

/// Mint one track source through T20 and return its proxy URL.
async fn mint_track_src<D>(
    store: &Store,
    dns: &D,
    target: &MintTarget<'_>,
    raw: &str,
) -> Result<String, bakawatch_media::proxy::mint::MintError>
where
    D: DnsLookup,
{
    let meta = MintMeta {
        playlist_body: None,
        referer: None,
        user_agent: None,
        room_id: Some(target.room_id.clone()),
        media_id: Some(target.item_id.clone()),
    };
    let token = mint_or_reuse(store, dns, target.allow, raw, meta, target.now_ms).await?;
    Ok(proxy_url(&token))
}

/// Mint every upstream URL of a resolved item before it is stored: the
/// playable URL (and the stream copies that carry the same upstream URL),
/// the thumbnail, and the YouTube caption tracks. A playable mint failure
/// fails the item; the thumbnail and caption mints are best-effort and drop
/// on failure, so no raw upstream URL takes their place.
///
/// # Errors
///
/// The playable mint failure message.
pub async fn mint_resolved<D>(
    store: &Store,
    dns: &D,
    media: ResolvedMedia,
    target: &MintTarget<'_>,
) -> Result<ResolvedMedia, String>
where
    D: DnsLookup,
{
    let playable = mint_playable_url(store, dns, &media, target).await?;
    let mut minted = media;
    apply_minted_playable(&mut minted, &playable);
    if let Some(raw) = minted.thumbnail_url.take() {
        minted.thumbnail_url = mint_thumbnail(store, dns, &raw, target).await;
    }
    minted.text_tracks = mint_caption_tracks(store, dns, minted.text_tracks, target).await;
    minted.audio_tracks = mint_audio_tracks(store, dns, minted.audio_tracks, target).await;
    Ok(minted)
}

/// Set the minted playable URL, and point every stream that carried the
/// upstream URL at the same minted URL, so the snapshot's `mediaStreams`
/// never holds a raw upstream URL.
fn apply_minted_playable(media: &mut ResolvedMedia, playable: &str) {
    let upstream = std::mem::replace(&mut media.playable_url, playable.to_owned());
    for stream in &mut media.streams {
        if stream.src == upstream {
            playable.clone_into(&mut stream.src);
        }
    }
}

/// Mint a resolved thumbnail image through T20. `None` on failure: the item
/// then keeps its generated (or no) thumbnail, never the raw URL.
async fn mint_thumbnail<D>(
    store: &Store,
    dns: &D,
    raw: &str,
    target: &MintTarget<'_>,
) -> Option<String>
where
    D: DnsLookup,
{
    let meta = MintMeta {
        playlist_body: None,
        referer: None,
        user_agent: None,
        room_id: Some(target.room_id.clone()),
        media_id: Some(target.item_id.clone()),
    };
    match mint_or_reuse(store, dns, target.allow, raw, meta, target.now_ms).await {
        Ok(token) => Some(proxy_url(&token)),
        Err(e) => {
            tracing::warn!(error = %e, "thumbnail mint failed; dropping thumbnail");
            None
        }
    }
}

/// Apply a resolver outcome to `item_id`, minting relay plans first (see
/// module docs). Pure state mutation + revision bump; persisting stays with
/// the caller.
pub async fn finalize_resolve<D>(
    state: &mut RoomState,
    store: &Store,
    dns: &D,
    outcome: Result<ResolvedMedia, ResolveFailure>,
    ctx: &PlaylistCtx<'_>,
    target: &MintTarget<'_>,
) -> Result<(), PlaylistCmdError>
where
    D: DnsLookup,
{
    match outcome {
        Ok(media) => match mint_resolved(store, dns, media, target).await {
            Ok(minted) => apply_resolved(state, &target.item_id, &minted, ctx),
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
pub async fn handle_abandoned_resolve_with_mint<D, F, Fut>(
    store: &Store,
    dns: &D,
    serve: &WsConfig,
    target: MintTarget<'_>,
    resolve: F,
) -> ReclaimDecision
where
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
    handle_abandoned_resolve(store, serve, room_id, item_id, |url, name| async move {
        let media = resolve(url, name).await?;
        let target = MintTarget {
            room_id: room.clone(),
            item_id: item.clone(),
            allow,
            now_ms,
        };
        mint_resolved(store, dns, media, &target)
            .await
            .map_err(|message| {
                ResolveFailure::MetadataFailed(format!("proxy mint failed: {message}"))
            })
    })
    .await
}

#[cfg(test)]
mod tests;
