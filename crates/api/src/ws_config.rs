//! Owning args → engine [`WsConfig`] seam.
//!
//! The engine and the socket transport never read the environment; this
//! filler copies the already-parsed owning args into the engine config and
//! hands it over.

use bakawatch_auth::config::AuthArgs;
use bakawatch_media::config::MediaArgs;
use bakawatch_realtime::config::{RealtimeArgs, WsConfig};
use bakawatch_store::config::StoreArgs;

/// Fill the engine [`WsConfig`] from the owner args. Every field the engine
/// reads is copied here (plus the media
/// [`YtDlpConfig`](bakawatch_media::ytdlp::YtDlpConfig), built from
/// [`MediaArgs::ytdlp_config`] with the store's Valkey URL).
#[must_use]
pub fn ws_config(
    auth: &AuthArgs,
    realtime: &RealtimeArgs,
    media: &MediaArgs,
    store: &StoreArgs,
) -> WsConfig {
    WsConfig {
        allow_anonymous: auth.allow_anonymous,
        youtube_iframe_default: realtime.youtube_iframe_default,
        room_playlist_limit: realtime.room_playlist_limit,
        room_action_log_limit: realtime.room_action_log_limit,
        playlist_import_max_items: realtime.playlist_import_max_items,
        resolve_queue_delay_ms: realtime.resolve_queue_delay_ms,
        ytdlp_timeout_ms: media.ytdlp_timeout_ms,
        proxy_allow_private_hosts: media.proxy_allow_private_hosts_normalized(),
        // Startup validation rejects a malformed list before this runs.
        jellyfin: media.jellyfin_servers().unwrap_or_default(),
        sponsorblock_base_url: media
            .sponsorblock_base_url
            .as_deref()
            .map(str::trim)
            .filter(|base| !base.is_empty())
            .map(str::to_owned),
        ytdlp: media.ytdlp_config(store.valkey_url.clone()),
    }
}
