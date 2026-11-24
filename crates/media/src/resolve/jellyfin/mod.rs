//! Jellyfin links (SYNC-245): classify item-page, Download and stream links
//! on a configured server, and resolve one item to a relay plan over its
//! transcoded master playlist.
//!
//! The server key comes from the configured [`JellyfinServer`], never from
//! the pasted URL. [`normalize_pasted`] turns a recognised link into the
//! key-free item page link, which is what the item stores as `sourceUrl`.
//! The master URL carries the key and lives only in the proxy token record
//! once [`super::super::resolve`] output is minted.

mod client;
mod collection;
#[cfg(test)]
mod collection_tests;
mod language;
#[cfg(test)]
mod tests;
mod tracks;

pub use client::resolve_link;
pub use collection::{CollectionEntry, collection_entries, is_collection};

use url::Url;

use crate::config::JellyfinServer;

/// The shape of a recognised Jellyfin link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkKind {
    /// `<base>/web/#/details?id=<itemId>`.
    ItemPage,
    /// `<base>/Items/<itemId>/Download`.
    Download,
    /// `<base>/Videos/<itemId>/…` (stream, main.m3u8, master.m3u8).
    Stream,
}

/// A link on a configured Jellyfin server, with the item it names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JellyfinLink<'a> {
    /// The configured server the link points at.
    pub server: &'a JellyfinServer,
    /// The item id (32 hex digits, optionally with dashes).
    pub item_id: String,
    /// Which of the accepted shapes matched.
    pub kind: LinkKind,
}

/// A pasted link on a configured server that carries an API key but is not
/// one of the accepted shapes. Refused, so the key never reaches a room.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("unsupported Jellyfin link: paste the item page link instead")]
pub struct UnsupportedLink;

/// Classify `raw` against the configured servers. `None` for a URL on no
/// configured server, or on one but not in an accepted shape.
#[must_use]
pub fn classify<'a>(raw: &str, servers: &'a [JellyfinServer]) -> Option<JellyfinLink<'a>> {
    let url = Url::parse(raw.trim()).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let (server, rest) = servers
        .iter()
        .find_map(|server| path_under_base(&url, server).map(|rest| (server, rest)))?;
    let (kind, item_id) = kind_and_id(&url, &rest)?;
    Some(JellyfinLink {
        server,
        item_id,
        kind,
    })
}

/// The key-free item page link for `server` and `item_id`.
#[must_use]
pub fn item_page_url(server: &JellyfinServer, item_id: &str) -> String {
    format!("{}/web/#/details?id={item_id}", server.base_url)
}

/// Normalize a pasted URL for storage and resolve.
///
/// A recognised link on a configured server becomes its key-free item page
/// link. Any other URL on a configured server that carries an API key is
/// refused. Everything else passes through unchanged.
///
/// # Errors
///
/// [`UnsupportedLink`] for a configured-server link that carries a key but
/// is not an accepted shape.
pub fn normalize_pasted(raw: &str, servers: &[JellyfinServer]) -> Result<String, UnsupportedLink> {
    if let Some(link) = classify(raw, servers) {
        return Ok(item_page_url(link.server, &link.item_id));
    }
    if carries_server_key(raw, servers) {
        return Err(UnsupportedLink);
    }
    Ok(raw.to_owned())
}

/// True when `raw` is on a configured server and names an API key in its
/// query (`ApiKey` or `api_key`, any case).
#[must_use]
pub fn carries_server_key(raw: &str, servers: &[JellyfinServer]) -> bool {
    let Ok(url) = Url::parse(raw.trim()) else {
        return false;
    };
    let on_server = servers
        .iter()
        .any(|server| path_under_base(&url, server).is_some());
    on_server
        && url.query_pairs().any(|(key, _)| {
            key.eq_ignore_ascii_case("apikey") || key.eq_ignore_ascii_case("api_key")
        })
}

/// The path of `url` below the server's base path, when `url` is on that
/// server's origin and under its base path.
fn path_under_base(url: &Url, server: &JellyfinServer) -> Option<String> {
    let base = Url::parse(&server.base_url).ok()?;
    if !url.scheme().eq_ignore_ascii_case(base.scheme())
        || !url.host_str()?.eq_ignore_ascii_case(base.host_str()?)
        || url.port_or_known_default() != base.port_or_known_default()
    {
        return None;
    }
    let prefix = base.path().trim_end_matches('/');
    let rest = url.path().strip_prefix(prefix)?;
    rest.starts_with('/').then(|| rest.to_owned())
}

/// The accepted shapes below the base path, with the item id.
fn kind_and_id(url: &Url, rest: &str) -> Option<(LinkKind, String)> {
    let segments: Vec<&str> = rest.trim_start_matches('/').split('/').collect();
    let lower: Vec<String> = segments.iter().map(|s| s.to_ascii_lowercase()).collect();
    let shape: Vec<&str> = lower.iter().map(String::as_str).collect();
    let kind = match shape.as_slice() {
        ["web"] | ["web", "" | "index.html"] => {
            return fragment_item_id(url).map(|id| (LinkKind::ItemPage, id));
        }
        ["items", _, "download"] => LinkKind::Download,
        ["videos", _, _, ..] => LinkKind::Stream,
        _ => return None,
    };
    let id = valid_item_id(segments.get(1)?)?;
    Some((kind, id))
}

/// The `id` of the `#/details?id=…` fragment route.
fn fragment_item_id(url: &Url) -> Option<String> {
    let fragment = url.fragment()?.trim_start_matches('/');
    let (route, query) = fragment.split_once('?')?;
    if !route.eq_ignore_ascii_case("details") {
        return None;
    }
    let id = url::form_urlencoded::parse(query.as_bytes())
        .find(|(key, _)| key == "id")
        .map(|(_, value)| value.into_owned())?;
    valid_item_id(&id)
}

/// Accept only what an item id can be: 32 hex digits, optionally grouped
/// with dashes (at most 36 characters). Anything else never reaches a path.
pub(super) fn valid_item_id(id: &str) -> Option<String> {
    let digits = id.chars().filter(char::is_ascii_hexdigit).count();
    let shaped = id.len() <= 36 && id.chars().all(|c| c.is_ascii_hexdigit() || c == '-');
    (digits == 32 && shaped).then(|| id.to_owned())
}
