//! The `playlist_item_sponsor_segments` table: the SponsorBlock segments of
//! one playlist item, ordered by `ord`. Cascades with its item.

use sea_orm::entity::prelude::*;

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
    pub category: String,
    pub action_type: String,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
