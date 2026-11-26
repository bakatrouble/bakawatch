//! DDL on `rooms`: the scalar columns and the owner index.

use sea_orm_migration::prelude::*;

use super::idens::Rooms;

/// One `ADD COLUMN` per statement (SQLite accepts only one per ALTER).
pub(super) async fn add_room_columns(manager: &SchemaManager<'_>) -> Result<(), DbErr> {
    let columns = vec![
        ColumnDef::new(Rooms::CreatorId)
            .string()
            .not_null()
            .default("")
            .to_owned(),
        ColumnDef::new(Rooms::CreatorKind)
            .string()
            .not_null()
            .default("user")
            .to_owned(),
        ColumnDef::new(Rooms::OwnerUpdatedAt)
            .big_integer()
            .not_null()
            .default(0)
            .to_owned(),
        ColumnDef::new(Rooms::YoutubeIframe).boolean().to_owned(),
        ColumnDef::new(Rooms::SponsorBlock).text().to_owned(),
        ColumnDef::new(Rooms::JoinPasswordEnabled)
            .boolean()
            .not_null()
            .default(false)
            .to_owned(),
        ColumnDef::new(Rooms::JoinPasswordUpdatedAt)
            .big_integer()
            .to_owned(),
        ColumnDef::new(Rooms::JoinPasswordHash).string().to_owned(),
        ColumnDef::new(Rooms::JoinPasswordSalt).string().to_owned(),
        ColumnDef::new(Rooms::AdmissionVersion)
            .big_integer()
            .not_null()
            .default(1)
            .to_owned(),
        ColumnDef::new(Rooms::DefaultJoinRole)
            .string()
            .not_null()
            .default("guest")
            .to_owned(),
        ColumnDef::new(Rooms::StructuralRevision)
            .big_integer()
            .not_null()
            .default(1)
            .to_owned(),
    ];
    for column in columns {
        manager
            .alter_table(
                Table::alter()
                    .table(Rooms::Table)
                    .add_column(column)
                    .to_owned(),
            )
            .await?;
    }
    Ok(())
}

/// The owner index covers the owner listing filter (`owner_id`, `owner_kind`).
pub(super) async fn replace_owner_index(manager: &SchemaManager<'_>) -> Result<(), DbErr> {
    manager
        .drop_index(
            Index::drop()
                .table(Rooms::Table)
                .name("idx_rooms_owner")
                .to_owned(),
        )
        .await?;
    manager
        .create_index(
            Index::create()
                .table(Rooms::Table)
                .col(Rooms::OwnerId)
                .col(Rooms::OwnerKind)
                .name("idx_rooms_owner")
                .to_owned(),
        )
        .await
}
