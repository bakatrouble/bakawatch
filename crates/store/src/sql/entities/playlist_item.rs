//! The `playlist_items` table: the durable half of each queue entry, keyed
//! by `(slug, item_id)`. `position` orders the queue. The resolver fields are
//! not here: they live in the per-item Valkey key.
//!
//! Chapters and sponsor segments are keyed by the item's composite key
//! `(slug, item_id)` and cascade with it.

use sea_orm::entity::prelude::*;

use bakawatch_schema::room::{DurableItem, ItemSourceKind, PlaylistChapter, SponsorSegment};

use super::rust_int;
use super::sql_int;
use crate::sql::SqlStoreError;

#[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
#[sea_orm(table_name = "playlist_items")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub slug: String,
    #[sea_orm(primary_key, auto_increment = false)]
    pub item_id: String,
    /// Index in the queue (0 is the head).
    pub position: i64,
    pub name: String,
    /// `remote_url` or `local_file`.
    pub source_kind: ItemSourceKind,
    pub source_url: String,
    pub duration_seconds: Option<f64>,
    pub duration_ms: Option<f64>,
    pub thumbnail_url: Option<String>,
    pub author: Option<String>,
    pub imported_from_playlist_id: Option<String>,
    pub local_media_id: Option<String>,
    pub local_mime_type: Option<String>,
    pub local_size_bytes: Option<i64>,
    pub local_origin_user_id: Option<String>,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    /// The room this item belongs to (`playlist_items.slug` -> `rooms.slug`).
    #[sea_orm(
        belongs_to = "super::room::Entity",
        from = "Column::Slug",
        to = "super::room::Column::Slug"
    )]
    Room,
    /// This item's chapters (`playlist_item_chapters` -> `(slug, item_id)`).
    #[sea_orm(has_many = "super::playlist_chapter::Entity")]
    Chapters,
    /// This item's sponsor segments
    /// (`playlist_item_sponsor_segments` -> `(slug, item_id)`).
    #[sea_orm(has_many = "super::playlist_segment::Entity")]
    SponsorSegments,
}

impl Related<super::room::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Room.def()
    }
}

impl Related<super::playlist_chapter::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Chapters.def()
    }
}

impl Related<super::playlist_segment::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::SponsorSegments.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}

impl Model {
    /// The `playlist_items` row of `item` at `position`.
    #[must_use]
    pub fn from_item(slug: &str, position: usize, item: &DurableItem) -> Self {
        Self {
            slug: slug.to_owned(),
            item_id: item.id.clone(),
            position: i64::try_from(position).unwrap_or(i64::MAX),
            name: item.name.clone(),
            source_kind: item.source_kind,
            source_url: item.source_url.clone(),
            duration_seconds: item.duration_seconds,
            duration_ms: item.duration_ms,
            thumbnail_url: item.thumbnail_url.clone(),
            author: item.author.clone(),
            imported_from_playlist_id: item.imported_from_playlist_id.clone(),
            local_media_id: item.local_media_id.clone(),
            local_mime_type: item.local_mime_type.clone(),
            local_size_bytes: item.local_size_bytes.map(sql_int),
            local_origin_user_id: item.local_origin_user_id.clone(),
        }
    }

    /// The durable item of this row, with the chapter and segment rows that
    /// belong to it.
    pub fn into_item(
        self,
        chapters: Vec<PlaylistChapter>,
        sponsor_segments: Vec<SponsorSegment>,
    ) -> Result<DurableItem, SqlStoreError> {
        Ok(DurableItem {
            id: self.item_id,
            name: self.name,
            source_kind: self.source_kind,
            source_url: self.source_url,
            duration_seconds: self.duration_seconds,
            duration_ms: self.duration_ms,
            thumbnail_url: self.thumbnail_url,
            author: self.author,
            imported_from_playlist_id: self.imported_from_playlist_id,
            local_media_id: self.local_media_id,
            local_mime_type: self.local_mime_type,
            local_size_bytes: self
                .local_size_bytes
                .map(|bytes| rust_int(bytes, "local size"))
                .transpose()?,
            local_origin_user_id: self.local_origin_user_id,
            chapters,
            sponsor_segments,
        })
    }
}
