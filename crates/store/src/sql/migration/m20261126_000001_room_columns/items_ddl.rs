//! DDL on the child tables: room roles, playlist items, chapters, segments.

use sea_orm_migration::prelude::*;
use sea_query::ForeignKeyAction;

use super::idens::{
    PlaylistItemChapters, PlaylistItemSponsorSegments, PlaylistItems, RoomRoles, Rooms,
};

/// The four child tables. Each references its parent with `ON UPDATE
/// CASCADE` (a slug rename moves the children) and `ON DELETE CASCADE`.
pub(super) async fn create_child_tables(manager: &SchemaManager<'_>) -> Result<(), DbErr> {
    create_room_roles(manager).await?;
    create_playlist_items(manager).await?;
    create_item_chapters(manager).await?;
    create_item_segments(manager).await
}

/// The `room_roles` table: one row per participant role, cascading with its room.
async fn create_room_roles(manager: &SchemaManager<'_>) -> Result<(), DbErr> {
    manager
        .create_table(
            Table::create()
                .table(RoomRoles::Table)
                .col(ColumnDef::new(RoomRoles::Slug).string().not_null())
                .col(ColumnDef::new(RoomRoles::UserId).string().not_null())
                .col(ColumnDef::new(RoomRoles::Role).string().not_null())
                .primary_key(Index::create().col(RoomRoles::Slug).col(RoomRoles::UserId))
                .foreign_key(
                    ForeignKey::create()
                        .from(RoomRoles::Table, RoomRoles::Slug)
                        .to(Rooms::Table, Rooms::Slug)
                        .on_update(ForeignKeyAction::Cascade)
                        .on_delete(ForeignKeyAction::Cascade),
                )
                .to_owned(),
        )
        .await?;
    Ok(())
}

/// The `playlist_items` table and its queue-position index.
async fn create_playlist_items(manager: &SchemaManager<'_>) -> Result<(), DbErr> {
    manager
        .create_table(
            Table::create()
                .table(PlaylistItems::Table)
                .col(ColumnDef::new(PlaylistItems::Slug).string().not_null())
                .col(ColumnDef::new(PlaylistItems::ItemId).string().not_null())
                .col(
                    ColumnDef::new(PlaylistItems::Position)
                        .big_integer()
                        .not_null(),
                )
                .col(ColumnDef::new(PlaylistItems::Name).string().not_null())
                .col(
                    ColumnDef::new(PlaylistItems::SourceKind)
                        .string()
                        .not_null(),
                )
                .col(ColumnDef::new(PlaylistItems::SourceUrl).string().not_null())
                .col(ColumnDef::new(PlaylistItems::DurationSeconds).double())
                .col(ColumnDef::new(PlaylistItems::DurationMs).double())
                .col(ColumnDef::new(PlaylistItems::ThumbnailUrl).string())
                .col(ColumnDef::new(PlaylistItems::Author).string())
                .col(ColumnDef::new(PlaylistItems::ImportedFromPlaylistId).string())
                .col(ColumnDef::new(PlaylistItems::LocalMediaId).string())
                .col(ColumnDef::new(PlaylistItems::LocalMimeType).string())
                .col(ColumnDef::new(PlaylistItems::LocalSizeBytes).big_integer())
                .col(ColumnDef::new(PlaylistItems::LocalOriginUserId).string())
                .primary_key(
                    Index::create()
                        .col(PlaylistItems::Slug)
                        .col(PlaylistItems::ItemId),
                )
                .foreign_key(
                    ForeignKey::create()
                        .from(PlaylistItems::Table, PlaylistItems::Slug)
                        .to(Rooms::Table, Rooms::Slug)
                        .on_update(ForeignKeyAction::Cascade)
                        .on_delete(ForeignKeyAction::Cascade),
                )
                .to_owned(),
        )
        .await?;
    manager
        .create_index(
            Index::create()
                .table(PlaylistItems::Table)
                .col(PlaylistItems::Slug)
                .col(PlaylistItems::Position)
                .name("idx_playlist_items_position")
                .to_owned(),
        )
        .await?;
    Ok(())
}

/// The `playlist_item_chapters` table, cascading with its item.
async fn create_item_chapters(manager: &SchemaManager<'_>) -> Result<(), DbErr> {
    manager
        .create_table(
            Table::create()
                .table(PlaylistItemChapters::Table)
                .col(
                    ColumnDef::new(PlaylistItemChapters::Slug)
                        .string()
                        .not_null(),
                )
                .col(
                    ColumnDef::new(PlaylistItemChapters::ItemId)
                        .string()
                        .not_null(),
                )
                .col(
                    ColumnDef::new(PlaylistItemChapters::Ord)
                        .big_integer()
                        .not_null(),
                )
                .col(
                    ColumnDef::new(PlaylistItemChapters::StartMs)
                        .big_integer()
                        .not_null(),
                )
                .col(
                    ColumnDef::new(PlaylistItemChapters::EndMs)
                        .big_integer()
                        .not_null(),
                )
                .col(
                    ColumnDef::new(PlaylistItemChapters::Title)
                        .text()
                        .not_null(),
                )
                .primary_key(
                    Index::create()
                        .col(PlaylistItemChapters::Slug)
                        .col(PlaylistItemChapters::ItemId)
                        .col(PlaylistItemChapters::Ord),
                )
                .foreign_key(&mut item_foreign_key(
                    PlaylistItemChapters::Table,
                    PlaylistItemChapters::Slug,
                    PlaylistItemChapters::ItemId,
                ))
                .to_owned(),
        )
        .await?;
    Ok(())
}

/// The `playlist_item_sponsor_segments` table, cascading with its item.
async fn create_item_segments(manager: &SchemaManager<'_>) -> Result<(), DbErr> {
    manager
        .create_table(
            Table::create()
                .table(PlaylistItemSponsorSegments::Table)
                .col(
                    ColumnDef::new(PlaylistItemSponsorSegments::Slug)
                        .string()
                        .not_null(),
                )
                .col(
                    ColumnDef::new(PlaylistItemSponsorSegments::ItemId)
                        .string()
                        .not_null(),
                )
                .col(
                    ColumnDef::new(PlaylistItemSponsorSegments::Ord)
                        .big_integer()
                        .not_null(),
                )
                .col(
                    ColumnDef::new(PlaylistItemSponsorSegments::StartMs)
                        .big_integer()
                        .not_null(),
                )
                .col(
                    ColumnDef::new(PlaylistItemSponsorSegments::EndMs)
                        .big_integer()
                        .not_null(),
                )
                .col(
                    ColumnDef::new(PlaylistItemSponsorSegments::Category)
                        .string()
                        .not_null(),
                )
                .col(
                    ColumnDef::new(PlaylistItemSponsorSegments::ActionType)
                        .string()
                        .not_null(),
                )
                .primary_key(
                    Index::create()
                        .col(PlaylistItemSponsorSegments::Slug)
                        .col(PlaylistItemSponsorSegments::ItemId)
                        .col(PlaylistItemSponsorSegments::Ord),
                )
                .foreign_key(&mut item_foreign_key(
                    PlaylistItemSponsorSegments::Table,
                    PlaylistItemSponsorSegments::Slug,
                    PlaylistItemSponsorSegments::ItemId,
                ))
                .to_owned(),
        )
        .await
}

/// Foreign key from an item's child table `(slug, item_id)` to
/// `playlist_items(slug, item_id)`.
fn item_foreign_key(
    child: impl Iden + 'static,
    slug: impl Iden + 'static,
    item_id: impl Iden + 'static,
) -> ForeignKeyCreateStatement {
    ForeignKey::create()
        .from_tbl(child)
        .from_col(slug)
        .from_col(item_id)
        .to_tbl(PlaylistItems::Table)
        .to_col(PlaylistItems::Slug)
        .to_col(PlaylistItems::ItemId)
        .on_update(ForeignKeyAction::Cascade)
        .on_delete(ForeignKeyAction::Cascade)
        .to_owned()
}
