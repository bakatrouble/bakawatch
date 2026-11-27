//! `m20261129_000001_camel_item_source_kind`: `playlist_items.source_kind`
//! stores the camelCase spelling of `ItemSourceKind` (`remoteUrl`,
//! `localFile`), matching the wire value.
//!
//! Only the values change: `remote_url` becomes `remoteUrl` and `local_file`
//! becomes `localFile`. The column and its type stay as they were. `down`
//! reverses both updates.

use sea_orm_migration::prelude::*;

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &'static str {
        "m20261129_000001_camel_item_source_kind"
    }
}

#[derive(DeriveIden)]
enum PlaylistItems {
    Table,
    SourceKind,
}

/// Rewrite every `source_kind` value from `from` to `to`.
async fn rewrite(manager: &SchemaManager<'_>, from: &str, to: &str) -> Result<(), DbErr> {
    manager
        .exec_stmt(
            Query::update()
                .table(PlaylistItems::Table)
                .value(PlaylistItems::SourceKind, to)
                .and_where(Expr::col(PlaylistItems::SourceKind).eq(from))
                .to_owned(),
        )
        .await
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        rewrite(manager, "remote_url", "remoteUrl").await?;
        rewrite(manager, "local_file", "localFile").await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        rewrite(manager, "remoteUrl", "remote_url").await?;
        rewrite(manager, "localFile", "local_file").await
    }
}
