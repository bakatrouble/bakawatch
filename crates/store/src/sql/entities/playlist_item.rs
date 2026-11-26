//! The `playlist_items` table: the durable half of each queue entry, keyed
//! by `(slug, item_id)`. `position` orders the queue. The resolver fields are
//! not here: they live in the per-item Valkey key.

use sea_orm::entity::prelude::*;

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
    pub source_kind: String,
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
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
