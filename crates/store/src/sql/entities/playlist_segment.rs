//! The `playlist_item_sponsor_segments` table: the SponsorBlock segments of
//! one playlist item, ordered by `ord`. Cascades with its item.

use sea_orm::entity::prelude::*;

use bakawatch_schema::room::{SponsorActionType, SponsorCategory};

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq)]
#[sea_orm(table_name = "playlist_item_sponsor_segments")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub slug: String,
    #[sea_orm(primary_key, auto_increment = false)]
    pub item_id: String,
    #[sea_orm(primary_key, auto_increment = false)]
    pub ord: i64,
    pub start_ms: i64,
    pub end_ms: i64,
    /// One of the SponsorBlock categories the resolver keeps.
    pub category: SponsorCategory,
    /// The action type; the resolver keeps only `skip`.
    pub action_type: SponsorActionType,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    /// The item this segment belongs to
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
