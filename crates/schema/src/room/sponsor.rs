//! SponsorBlock vocabulary (SYNC-259): segments on an item, the room's
//! SponsorBlock settings, and the ephemeral skip state of the playhead.
//!
//! Segments are fetched once per item at resolve time and ride on the
//! playlist item. The settings are durable room settings. The skip state
//! lives on [`Playback`](super::Playback) so every member sees a pending
//! skip and the last skip in the room timeline.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[cfg(feature = "sea-orm")]
use sea_orm::{DeriveActiveEnum, EnumIter};

/// Categories the room knows, in the order the settings UI lists them.
pub const SPONSOR_CATEGORIES: [&str; 8] = [
    "sponsor",
    "selfpromo",
    "interaction",
    "intro",
    "outro",
    "preview",
    "filler",
    "music_offtopic",
];

/// Grace (ms) between the room entering a skip segment and the server seeking
/// past it. Owners and moderators can cancel during the grace.
pub const SKIP_GRACE_MS: i64 = 2_000;

/// Per-category choice: `skip` seeks past the segment, `show` only draws it,
/// `off` neither draws nor skips it.
/// @openapi
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SponsorMode {
    Skip,
    Show,
    Off,
}

/// SponsorBlock category of a segment: the closed set the room knows. The
/// resolver's fetch drops any other upstream category, so a segment can only
/// hold one of these. The stored and wire text is the snake_case name.
/// @openapi
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "sea-orm", derive(EnumIter, DeriveActiveEnum))]
#[cfg_attr(
    feature = "sea-orm",
    sea_orm(
        rs_type = "String",
        db_type = "String(sea_orm::sea_query::StringLen::None)"
    )
)]
#[serde(rename_all = "snake_case")]
pub enum SponsorCategory {
    /// Paid promotion.
    #[cfg_attr(feature = "sea-orm", sea_orm(string_value = "sponsor"))]
    Sponsor,
    /// Self-promotion.
    #[cfg_attr(feature = "sea-orm", sea_orm(string_value = "selfpromo"))]
    Selfpromo,
    /// Like/subscribe reminder.
    #[cfg_attr(feature = "sea-orm", sea_orm(string_value = "interaction"))]
    Interaction,
    /// Intro animation.
    #[cfg_attr(feature = "sea-orm", sea_orm(string_value = "intro"))]
    Intro,
    /// Outro card.
    #[cfg_attr(feature = "sea-orm", sea_orm(string_value = "outro"))]
    Outro,
    /// Recap or preview.
    #[cfg_attr(feature = "sea-orm", sea_orm(string_value = "preview"))]
    Preview,
    /// Filler tangent.
    #[cfg_attr(feature = "sea-orm", sea_orm(string_value = "filler"))]
    Filler,
    /// Non-music section of a music video.
    #[cfg_attr(feature = "sea-orm", sea_orm(string_value = "music_offtopic"))]
    MusicOfftopic,
}

impl SponsorCategory {
    /// Every category, in the order of [`SPONSOR_CATEGORIES`].
    pub const ALL: [Self; 8] = [
        Self::Sponsor,
        Self::Selfpromo,
        Self::Interaction,
        Self::Intro,
        Self::Outro,
        Self::Preview,
        Self::Filler,
        Self::MusicOfftopic,
    ];

    /// The category id as SponsorBlock names it (also the stored text).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Sponsor => "sponsor",
            Self::Selfpromo => "selfpromo",
            Self::Interaction => "interaction",
            Self::Intro => "intro",
            Self::Outro => "outro",
            Self::Preview => "preview",
            Self::Filler => "filler",
            Self::MusicOfftopic => "music_offtopic",
        }
    }
}

/// SponsorBlock action type of a segment. The resolver keeps only `skip`,
/// so this set has one member; it is typed so the stored text is checked.
/// @openapi
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "sea-orm", derive(EnumIter, DeriveActiveEnum))]
#[cfg_attr(
    feature = "sea-orm",
    sea_orm(
        rs_type = "String",
        db_type = "String(sea_orm::sea_query::StringLen::None)"
    )
)]
#[serde(rename_all = "snake_case")]
pub enum SponsorActionType {
    /// The room seeks past the segment.
    #[cfg_attr(feature = "sea-orm", sea_orm(string_value = "skip"))]
    Skip,
}

impl SponsorMode {
    /// Room default for a category when the room has no explicit choice:
    /// ads and interaction reminders are skipped, the rest is only shown.
    #[must_use]
    pub fn default_for(category: SponsorCategory) -> Self {
        match category {
            SponsorCategory::Sponsor
            | SponsorCategory::Selfpromo
            | SponsorCategory::Interaction => Self::Skip,
            _ => Self::Show,
        }
    }
}

/// One SponsorBlock segment on an item's timeline. Only `skip` actions are
/// kept by the resolver; `actionType` is kept on the wire for clients.
/// @openapi
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SponsorSegment {
    /// Segment start on the item timeline (ms).
    pub start_ms: u64,
    /// Segment end on the item timeline (ms), after the start.
    pub end_ms: u64,
    /// SponsorBlock category.
    pub category: SponsorCategory,
    /// SponsorBlock action type; `skip` for every segment kept.
    pub action_type: SponsorActionType,
}

/// The room's SponsorBlock settings (durable). Absent categories use
/// [`SponsorMode::default_for`].
/// @openapi
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SponsorBlockSettings {
    /// Whether SponsorBlock applies to this room at all.
    pub enabled: bool,
    /// Explicit per-category choices, keyed by category id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub categories: BTreeMap<String, SponsorMode>,
}

impl Default for SponsorBlockSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            categories: BTreeMap::new(),
        }
    }
}

impl SponsorBlockSettings {
    /// The effective choice for one category.
    #[must_use]
    pub fn mode(&self, category: SponsorCategory) -> SponsorMode {
        self.categories
            .get(category.as_str())
            .copied()
            .unwrap_or_else(|| SponsorMode::default_for(category))
    }

    /// Whether the room skips segments of `category` right now.
    #[must_use]
    pub fn skips(&self, category: SponsorCategory) -> bool {
        self.enabled && self.mode(category) == SponsorMode::Skip
    }

    /// Every known category with its effective choice, for the snapshot.
    #[must_use]
    pub fn effective(&self) -> BTreeMap<String, SponsorMode> {
        SponsorCategory::ALL
            .into_iter()
            .map(|category| (category.as_str().to_owned(), self.mode(category)))
            .collect()
    }
}

/// `sponsorBlock` in the settings body. Absent parts stay unchanged; each
/// category value must be `skip`, `show`, or `off`.
/// @openapi
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SponsorBlockPatch {
    /// Turn SponsorBlock on or off for the room.
    #[serde(default)]
    pub enabled: Option<bool>,
    /// Per-category choices to set; categories not listed keep their value.
    #[serde(default)]
    pub categories: BTreeMap<String, SponsorMode>,
}

/// A segment the room entered and will seek past once the grace ends.
/// @openapi
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingSkip {
    /// Segment start (ms) on the item timeline.
    pub start_ms: i64,
    /// Segment end (ms): the seek target.
    pub end_ms: i64,
    /// Category of the segment.
    pub category: SponsorCategory,
    /// Server clock (ms) when the room entered the segment.
    pub since_ms: i64,
}

/// The last automatic skip, kept so an owner or moderator can undo it.
/// @openapi
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkipRecord {
    /// Segment start (ms).
    pub start_ms: i64,
    /// Segment end (ms): where the room was seeked to.
    pub end_ms: i64,
    /// Category of the segment.
    pub category: SponsorCategory,
    /// Playhead (ms) the room was at before the seek.
    pub from_ms: i64,
    /// Server clock (ms) of the skip.
    pub at_ms: i64,
}

/// Ephemeral SponsorBlock state of the current item. Reset when the item
/// changes.
/// @openapi
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SponsorPlayback {
    /// Item the state belongs to.
    pub item_id: String,
    /// Skip in its grace period, when the room entered a skip segment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending: Option<PendingSkip>,
    /// Start (ms) of each segment the room plays through without skipping
    /// (cancelled, or undone). A seek back before the start clears its entry.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cancelled: Vec<i64>,
    /// Last automatic skip, for undo.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_skip: Option<SkipRecord>,
}
