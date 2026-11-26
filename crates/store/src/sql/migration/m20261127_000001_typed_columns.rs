//! `m20261127_000001_typed_columns`: the timestamp columns written by the
//! earlier migrations become `timestamp with time zone` columns.
//!
//! The room times (`rooms.created_at`, `rooms.updated_at`,
//! `rooms.empty_since_ms`) and the account and identity times
//! (`accounts.created_at`, `identities.created_at`) are deployed: the init
//! migration created them as `BIGINT` unix millis and as seconds in `TEXT`.
//! Each becomes a date-time column the same way. A new column is added, every
//! row is converted in Rust from the stored value, the old column is dropped,
//! and the new one is renamed to the old name. The conversion is in Rust
//! because the SQL for a unix epoch differs between SQLite and Postgres; the
//! DDL is the same on both.
//!
//! Values that cannot be converted: a room timestamp outside the range of a
//! date-time fails the migration (the stored millis are written by this code,
//! so that is corruption to stop on). An account or identity time that is not
//! an integer of seconds becomes the epoch with a warning: the row is still
//! the account or the link, and losing it would lock the user out.
//!
//! The index on `rooms.empty_since_ms` is dropped before its column and
//! recreated on the new column.

use sea_orm::Value as SqlValue;
use sea_orm_migration::prelude::*;
use sea_query::{Expr, Query};
use time::OffsetDateTime;

pub(super) struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &'static str {
        "m20261127_000001_typed_columns"
    }
}

/// The default of a converted column while rows are being filled: the
/// epoch. Every row is overwritten before the migration commits.
const EPOCH_TEXT: &str = "1970-01-01T00:00:00Z";

#[derive(DeriveIden)]
enum Rooms {
    Table,
    Slug,
    CreatedAt,
    UpdatedAt,
    EmptySinceMs,
    CreatedAtTz,
    UpdatedAtTz,
    EmptySinceMsTz,
}

#[derive(DeriveIden)]
enum Accounts {
    Table,
    Uid,
    CreatedAt,
    CreatedAtTz,
}

#[derive(DeriveIden)]
enum Identities {
    Table,
    Provider,
    Subject,
    CreatedAt,
    CreatedAtTz,
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    fn use_transaction(&self) -> Option<bool> {
        Some(true)
    }

    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        convert_rooms(manager).await?;
        convert_accounts(manager).await?;
        convert_identities(manager).await
    }
}

/// A new `timestamp with time zone` column beside the old one. `nullable`
/// keeps the column optional (the empty mark); otherwise it is `NOT NULL`
/// with the epoch as its default, which SQLite requires for an added column.
async fn add_temp(
    manager: &SchemaManager<'_>,
    table: &'static str,
    column: impl IntoIden,
    nullable: bool,
) -> Result<(), DbErr> {
    let mut def = ColumnDef::new(column);
    def.timestamp_with_time_zone();
    if !nullable {
        def.not_null().default(EPOCH_TEXT);
    }
    manager
        .alter_table(
            Table::alter()
                .table(Alias::new(table))
                .add_column(def.clone())
                .to_owned(),
        )
        .await
}

/// A unix-millis value as the date-time column value (UTC).
fn at_millis(ms: i64) -> Result<SqlValue, DbErr> {
    OffsetDateTime::from_unix_timestamp_nanos(i128::from(ms) * 1_000_000)
        .map(|at| SqlValue::TimeDateTimeWithTimeZone(Some(at)))
        .map_err(|err| DbErr::Migration(format!("timestamp {ms} ms: {err}")))
}

/// A seconds-as-text value as the date-time column value (UTC). Not an
/// integer: the epoch, with a warning naming the row.
fn at_secs_text(text: &str, row: &str) -> SqlValue {
    let secs = text
        .parse::<i64>()
        .ok()
        .and_then(|secs| OffsetDateTime::from_unix_timestamp(secs).ok());
    if let Some(at) = secs {
        return SqlValue::TimeDateTimeWithTimeZone(Some(at));
    }
    tracing::warn!(
        row,
        value = text,
        "migration: created_at is not unix seconds; using the epoch"
    );
    SqlValue::TimeDateTimeWithTimeZone(Some(OffsetDateTime::UNIX_EPOCH))
}

/// Drop the old column and give the converted one its name.
async fn swap_in(
    manager: &SchemaManager<'_>,
    table: &'static str,
    old: impl IntoIden,
    temp: impl IntoIden,
    new: impl IntoIden,
) -> Result<(), DbErr> {
    manager
        .alter_table(
            Table::alter()
                .table(Alias::new(table))
                .drop_column(old)
                .to_owned(),
        )
        .await?;
    manager
        .alter_table(
            Table::alter()
                .table(Alias::new(table))
                .rename_column(temp, new)
                .to_owned(),
        )
        .await
}

/// `rooms`: the three room times, with the empty-mark index rebuilt.
async fn convert_rooms(manager: &SchemaManager<'_>) -> Result<(), DbErr> {
    add_temp(manager, "rooms", Rooms::CreatedAtTz, false).await?;
    add_temp(manager, "rooms", Rooms::UpdatedAtTz, false).await?;
    add_temp(manager, "rooms", Rooms::EmptySinceMsTz, true).await?;
    let db = manager.get_connection();
    let select = Query::select()
        .columns([
            Rooms::Slug,
            Rooms::CreatedAt,
            Rooms::UpdatedAt,
            Rooms::EmptySinceMs,
        ])
        .from(Rooms::Table)
        .to_owned();
    for row in db.query_all(&select).await? {
        let slug: String = row.try_get("", "slug")?;
        let created: i64 = row.try_get("", "created_at")?;
        let updated: i64 = row.try_get("", "updated_at")?;
        let empty: Option<i64> = row.try_get("", "empty_since_ms")?;
        let empty = match empty {
            Some(ms) => at_millis(ms)?,
            None => SqlValue::TimeDateTimeWithTimeZone(None),
        };
        let update = Query::update()
            .table(Rooms::Table)
            .values([
                (Rooms::CreatedAtTz, at_millis(created)?.into()),
                (Rooms::UpdatedAtTz, at_millis(updated)?.into()),
                (Rooms::EmptySinceMsTz, empty.into()),
            ])
            .and_where(Expr::col(Rooms::Slug).eq(slug))
            .to_owned();
        db.execute(&update).await?;
    }
    manager
        .drop_index(
            Index::drop()
                .table(Rooms::Table)
                .name("idx_rooms_empty_since")
                .to_owned(),
        )
        .await?;
    swap_in(
        manager,
        "rooms",
        Rooms::CreatedAt,
        Rooms::CreatedAtTz,
        Rooms::CreatedAt,
    )
    .await?;
    swap_in(
        manager,
        "rooms",
        Rooms::UpdatedAt,
        Rooms::UpdatedAtTz,
        Rooms::UpdatedAt,
    )
    .await?;
    swap_in(
        manager,
        "rooms",
        Rooms::EmptySinceMs,
        Rooms::EmptySinceMsTz,
        Rooms::EmptySinceMs,
    )
    .await?;
    manager
        .create_index(
            Index::create()
                .table(Rooms::Table)
                .col(Rooms::EmptySinceMs)
                .name("idx_rooms_empty_since")
                .to_owned(),
        )
        .await
}

/// `accounts.created_at`: seconds as text, converted row by row.
async fn convert_accounts(manager: &SchemaManager<'_>) -> Result<(), DbErr> {
    add_temp(manager, "accounts", Accounts::CreatedAtTz, false).await?;
    let db = manager.get_connection();
    let select = Query::select()
        .columns([Accounts::Uid, Accounts::CreatedAt])
        .from(Accounts::Table)
        .to_owned();
    for row in db.query_all(&select).await? {
        let uid: String = row.try_get("", "uid")?;
        let text: String = row.try_get("", "created_at")?;
        let update = Query::update()
            .table(Accounts::Table)
            .values([(Accounts::CreatedAtTz, at_secs_text(&text, &uid).into())])
            .and_where(Expr::col(Accounts::Uid).eq(uid))
            .to_owned();
        db.execute(&update).await?;
    }
    swap_in(
        manager,
        "accounts",
        Accounts::CreatedAt,
        Accounts::CreatedAtTz,
        Accounts::CreatedAt,
    )
    .await
}

/// `identities.created_at`: seconds as text, converted row by row. The
/// composite key identifies the row.
async fn convert_identities(manager: &SchemaManager<'_>) -> Result<(), DbErr> {
    add_temp(manager, "identities", Identities::CreatedAtTz, false).await?;
    let db = manager.get_connection();
    let select = Query::select()
        .columns([
            Identities::Provider,
            Identities::Subject,
            Identities::CreatedAt,
        ])
        .from(Identities::Table)
        .to_owned();
    for row in db.query_all(&select).await? {
        let provider: String = row.try_get("", "provider")?;
        let subject: String = row.try_get("", "subject")?;
        let text: String = row.try_get("", "created_at")?;
        let update = Query::update()
            .table(Identities::Table)
            .values([(
                Identities::CreatedAtTz,
                at_secs_text(&text, &subject).into(),
            )])
            .and_where(Expr::col(Identities::Provider).eq(provider))
            .and_where(Expr::col(Identities::Subject).eq(subject))
            .to_owned();
        db.execute(&update).await?;
    }
    swap_in(
        manager,
        "identities",
        Identities::CreatedAt,
        Identities::CreatedAtTz,
        Identities::CreatedAt,
    )
    .await
}
