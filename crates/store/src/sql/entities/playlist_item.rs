//! The `playlist_items` table: the durable half of each queue entry, keyed
//! by `(slug, item_id)`. `position` orders the queue. The resolver fields are
//! not here: they live in the per-item Valkey key.
//!
//! Chapters and sponsor segments are keyed by the item's composite key
//! `(slug, item_id)` and cascade with it.

use sea_orm::entity::prelude::*;

use bakawatch_schema::room::ItemSourceKind;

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
