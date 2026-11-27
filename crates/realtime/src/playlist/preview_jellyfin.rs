//! Jellyfin series and season links in the playlist preview.
//!
//! A configured Jellyfin link to a Series or Season enumerates its episodes
//! through the media crate ([`collection_entries`]) and feeds the same
//! preview as a yt-dlp playlist: same cap, duplicate flags, and stored
//! record. Thumbnails are minted through the proxy before the record is
//! stored, so the server key stays in the token records only.
//!
//! The add path uses [`names_collection`] to route a pasted series or season
//! link to the preview instead of adding it as one item.

use bakawatch_egress::guard::{AllowList, DnsLookup};
use bakawatch_media::config::JellyfinServer;
use bakawatch_media::proxy::mint::mint_or_reuse;
use bakawatch_media::resolve::jellyfin::{self, CollectionEntry, JellyfinLink};
use bakawatch_store::Store;
use bakawatch_store::repos::tokens::{MintMeta, proxy_url};

use crate::playlist::preview::{PreviewError, RawEntry};
use bakawatch_schema::shared::playlist::PreviewEntry;

/// Whether `raw` is a configured Jellyfin link that names a series or
/// season. A failed lookup answers `false`: the add goes on, and the resolver
/// reports the failure when the item resolves.
pub async fn names_collection(raw: &str, servers: &[JellyfinServer]) -> bool {
    let Some(link) = jellyfin::classify(raw, servers) else {
        return false;
    };
    jellyfin::is_collection(&link).await.unwrap_or(false)
}

/// Enumerate a configured Jellyfin link into raw preview entries.
///
/// # Errors
///
/// [`PreviewError::NotAPlaylist`] for a single item, or
/// [`PreviewError::FetchFailed`] with the media crate's fixed wording.
pub async fn collection_raw_entries(
    link: &JellyfinLink<'_>,
) -> Result<Vec<RawEntry>, PreviewError> {
    let entries = jellyfin::collection_entries(link)
        .await
        .map_err(|err| PreviewError::FetchFailed(err.to_string()))?
        .ok_or(PreviewError::NotAPlaylist)?;
    Ok(entries.into_iter().map(RawEntry::from).collect())
}

/// Mint each preview entry's thumbnail through the proxy. `raw[i]` and
/// `entries[i]` describe the same episode (the entries are the capped prefix
/// of `raw`). A failed mint leaves the entry without a thumbnail; the keyed
/// source is never copied onto the entry.
pub async fn mint_thumbnails<D>(
    store: &Store,
    dns: &D,
    allow: &AllowList,
    room_id: &str,
    raw: &[RawEntry],
    entries: &mut [PreviewEntry],
    now_ms: u64,
) where
    D: DnsLookup + Sync,
{
    for (entry, source) in entries.iter_mut().zip(raw) {
        let Some(source) = source.thumbnail_source.as_deref() else {
            continue;
        };
        let meta = MintMeta {
            room_id: Some(room_id.to_owned()),
            ..MintMeta::default()
        };
        if let Ok(token) = mint_or_reuse(store, dns, allow, source, meta, now_ms).await {
            entry.thumbnail_url = Some(proxy_url(&token));
        } else {
            tracing::warn!("jellyfin preview thumbnail mint failed; dropping it");
        }
    }
}

impl From<CollectionEntry> for RawEntry {
    fn from(entry: CollectionEntry) -> Self {
        RawEntry {
            url: entry.url,
            title: entry.title,
            duration_secs: entry.duration_secs,
            unavailable: entry.unavailable,
            thumbnail_source: entry.thumbnail_source,
        }
    }
}
