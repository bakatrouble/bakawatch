//! `m20261128_000001_rename_empty_since`: `rooms.empty_since_ms` becomes
//! `rooms.empty_since`.
//!
//! The column became a `timestamp with time zone` in `m20261127`; the `_ms`
//! suffix named the unix-millis integer it replaced, so the name is corrected
//! to match the value. Rename only: the values are unchanged, and the
//! `idx_rooms_empty_since` index follows its column on both backends.

use sea_orm_migration::prelude::*;

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &'static str {
        "m20261128_000001_rename_empty_since"
    }
}

#[derive(DeriveIden)]
enum Rooms {
    Table,
    EmptySinceMs,
    EmptySince,
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .alter_table(
                Table::alter()
                    .table(Rooms::Table)
                    .rename_column(Rooms::EmptySinceMs, Rooms::EmptySince)
                    .to_owned(),
            )
            .await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .alter_table(
                Table::alter()
                    .table(Rooms::Table)
                    .rename_column(Rooms::EmptySince, Rooms::EmptySinceMs)
                    .to_owned(),
            )
            .await
    }
}
