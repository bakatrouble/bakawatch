//! The `playlist_item_chapters` table: the chapters of one playlist item,
//! ordered by `ord`. Cascades with its item.

use sea_orm::entity::prelude::*;

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq)]
#[sea_orm(table_name = "playlist_item_chapters")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub slug: String,
    #[sea_orm(primary_key, auto_increment = false)]
    pub item_id: String,
    #[sea_orm(primary_key, auto_increment = false)]
    pub ord: i64,
    pub start_ms: i64,
    pub end_ms: i64,
    pub title: String,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    /// The item this chapter belongs to
    /// (composite key `(slug, item_id)`).
    #[sea_orm(
        belongs_to = "super::playlist_item::Entity",
        from = "(Column::Slug, Column::ItemId)",
        to = "(super::playlist_item::Column::Slug, super::playlist_item::Column::ItemId)"
    )]
    PlaylistItem,
}

impl Related<super::playlist_item::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::PlaylistItem.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}
