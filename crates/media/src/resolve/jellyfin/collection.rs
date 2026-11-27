//! Jellyfin series and season links as playlist previews.
//!
//! A Series or Season item enumerates its episodes through
//! `GET /Shows/{seriesId}/Episodes`: a season adds `SeasonId`, a series takes
//! every episode. Order is season, then episode number (`ParentIndexNumber`,
//! `IndexNumber`). Season 0 (specials) of a series goes last, not dropped: a
//! series import keeps every episode the server lists. A season link lists
//! its season in plain order, season 0 included.
//!
//! Episodes with `LocationType` `Virtual` (missing from disk) stay listed,
//! marked unavailable. Each entry's URL is the key-free item page link of
//! the episode, so an import adds plain items that resolve lazily through
//! the single-item path. The Primary image keeps the key: it leaves this
//! module only as the keyed upstream URL, which the realtime caller mints
//! into a proxy token before anything is stored.

use std::collections::HashMap;

use serde::Deserialize;

use super::client::{ItemDto, TICKS_PER_SECOND, get_json};
use super::{JellyfinLink, valid_item_id};
use crate::config::JellyfinServer;
use crate::model::ResolveFailure;

/// Unavailability reason for an episode the server lists but does not hold.
pub const VIRTUAL_EPISODE_REASON: &str = "missing episode: not on the Jellyfin server";

/// One episode of a series or season, as a playlist preview entry.
#[derive(Debug, Clone, PartialEq)]
pub struct CollectionEntry {
    /// Key-free item page link of the episode.
    pub url: String,
    /// `SxxEyy – Name` when the numbers are known, else the name.
    pub title: String,
    /// Runtime in seconds, when the server reports one.
    pub duration_secs: Option<f64>,
    /// Why the episode cannot be imported (virtual episode), when so.
    pub unavailable: Option<String>,
    /// Keyed `Images/Primary` URL. The caller mints it; it is never stored.
    pub thumbnail_source: Option<String>,
}

/// The subset of `GET /Shows/{id}/Episodes` the preview reads.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct EpisodesDto {
    #[serde(default)]
    items: Vec<EpisodeDto>,
}

/// One episode of the listing.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct EpisodeDto {
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    parent_index_number: Option<i64>,
    #[serde(default)]
    index_number: Option<i64>,
    #[serde(default)]
    run_time_ticks: Option<i64>,
    #[serde(default)]
    location_type: Option<String>,
    #[serde(default)]
    image_tags: HashMap<String, String>,
}

/// Sort key: specials (season 0) after the other seasons for a series only;
/// then season and episode number, unknown numbers last.
fn order_key(is_series: bool, episode: &EpisodeDto) -> (bool, i64, i64) {
    let season = episode.parent_index_number.unwrap_or(i64::MAX);
    (
        is_series && season == 0,
        season,
        episode.index_number.unwrap_or(i64::MAX),
    )
}

impl ItemDto {
    /// The series id of a season, from its `SeriesId`.
    fn series_of(&self) -> Result<String, ResolveFailure> {
        self.series_id
            .as_deref()
            .and_then(valid_item_id)
            .ok_or_else(|| {
                ResolveFailure::MetadataFailed("Jellyfin self has no valid series".to_owned())
            })
    }
}

impl EpisodeDto {
    /// `SxxEyy – Name` when both numbers are known, else the name alone.
    fn episode_title(&self) -> String {
        match (self.parent_index_number, self.index_number) {
            (Some(season), Some(number)) => {
                format!("S{season:02}E{number:02} – {}", self.name)
            }
            _ => self.name.clone(),
        }
    }
}

impl JellyfinServer {
    /// One preview entry for `episode`.
    fn entry(&self, episode: &EpisodeDto) -> CollectionEntry {
        let unavailable = (episode.location_type.as_deref() == Some("Virtual"))
            .then(|| VIRTUAL_EPISODE_REASON.to_owned());
        let thumbnail_source = episode
            .image_tags
            .contains_key("Primary")
            .then(|| {
                self.keyed_url(&format!("Items/{}/Images/Primary", episode.id), &[])
                    .ok()
                    .map(|url| url.to_string())
            })
            .flatten();
        CollectionEntry {
            url: self.item_page_url(&episode.id),
            title: episode.episode_title(),
            // Whole seconds, as the single-item path reports them.
            duration_secs: episode
                .run_time_ticks
                .filter(|ticks| *ticks > 0)
                .and_then(|ticks| u32::try_from(ticks / TICKS_PER_SECOND).ok())
                .map(f64::from),
            unavailable,
            thumbnail_source,
        }
    }
}

impl JellyfinLink<'_> {
    /// Enumerate the episodes of a series or season link, in playlist order.
    ///
    /// `Ok(None)` when the linked item is neither a Series nor a Season; the
    /// caller then treats the link as a single item.
    ///
    /// # Errors
    ///
    /// Lookup and transport failures as [`ResolveFailure`], with fixed wording
    /// (no message carries the key).
    pub async fn collection_entries(&self) -> Result<Option<Vec<CollectionEntry>>, ResolveFailure> {
        let item = self.server.fetch_item(&self.item_id).await?;
        let (series, season) = match item.kind.as_str() {
            "Series" => (self.item_id.clone(), None),
            "Season" => (item.series_of()?, Some(self.item_id.clone())),
            _ => return Ok(None),
        };
        let mut pairs = Vec::new();
        if let Some(season) = season.as_deref() {
            pairs.push(("SeasonId", season));
        }
        let listing: EpisodesDto =
            get_json(self.server, &format!("Shows/{series}/Episodes"), &pairs).await?;
        let mut episodes = listing.items;
        episodes.sort_by_key(|episode| order_key(season.is_none(), episode));
        Ok(Some(
            episodes
                .iter()
                .filter(|episode| valid_item_id(&episode.id).is_some())
                .map(|episode| self.server.entry(episode))
                .collect(),
        ))
    }
}

impl JellyfinLink<'_> {
    /// Whether `link` names a series or season. The item fetch is the only
    /// network call; the add path uses it to route a collection to preview.
    ///
    /// # Errors
    ///
    /// As [`collection_entries`].
    pub async fn is_collection(&self) -> Result<bool, ResolveFailure> {
        let item = self.server.fetch_item(&self.item_id).await?;
        Ok(matches!(item.kind.as_str(), "Series" | "Season"))
    }
}
