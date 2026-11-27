//! `m20261130_000001_owner_roles`: owners are rows of `room_roles` with role
//! `owner`. The `rooms` owner columns go.
//!
//! `up` runs in this order:
//!
//! 1. A `room_roles` row with role `owner` that belongs to a user who is not
//!    the room's `owner_id` becomes `moderator`. Before this change a former
//!    owner kept the owner role after a transfer; the single owner is now
//!    the only owner the old column named.
//! 2. Each `rooms.owner_id` gets a `room_roles` row with role `owner`. A row
//!    that already exists for that user is kept as it is.
//! 3. The owner index and the `owner_id`, `owner_kind`, and
//!    `owner_updated_at` columns are dropped.
//!
//! `down` restores the columns and fills `owner_id` from the room's first
//! owner (by user id). `owner_kind` comes back as `user`, and
//! `owner_updated_at` as the room's `updated_at`: the values are not kept
//! anywhere else, so they are approximations. The restored `owner_updated_at`
//! stays nullable, since SQLite cannot change a column's nullability in place.

use sea_orm_migration::prelude::*;

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &'static str {
        "m20261130_000001_owner_roles"
    }
}

#[derive(DeriveIden)]
enum Rooms {
    Table,
    OwnerId,
    OwnerKind,
    OwnerUpdatedAt,
}

const OWNER_INDEX: &str = "idx_rooms_owner";

/// Demote the stale owner rows: an `owner` role row whose user is not the
/// room's `owner_id`.
const DEMOTE_STALE_OWNERS: &str = "UPDATE room_roles SET role = 'moderator' \
     WHERE role = 'owner' AND NOT EXISTS (\
         SELECT 1 FROM rooms r WHERE r.slug = room_roles.slug \
         AND r.owner_id = room_roles.user_id)";

/// Each room's `owner_id` as an `owner` role row; an existing row is kept.
const INSERT_OWNER_ROWS: &str = "INSERT INTO room_roles (slug, user_id, role) \
     SELECT slug, owner_id, 'owner' FROM rooms WHERE 1 = 1 \
     ON CONFLICT (slug, user_id) DO NOTHING";

/// Fill the restored `owner_id` from the room's first owner.
const RESTORE_OWNER_ID: &str = "UPDATE rooms SET owner_id = COALESCE(\
     (SELECT MIN(user_id) FROM room_roles \
      WHERE room_roles.slug = rooms.slug AND room_roles.role = 'owner'), '')";

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let db = manager.get_connection();
        db.execute_unprepared(DEMOTE_STALE_OWNERS).await?;
        db.execute_unprepared(INSERT_OWNER_ROWS).await?;
        manager
            .drop_index(
                Index::drop()
                    .table(Rooms::Table)
                    .name(OWNER_INDEX)
                    .to_owned(),
            )
            .await?;
        for column in [Rooms::OwnerId, Rooms::OwnerKind, Rooms::OwnerUpdatedAt] {
            manager
                .alter_table(
                    Table::alter()
                        .table(Rooms::Table)
                        .drop_column(column)
                        .to_owned(),
                )
                .await?;
        }
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .alter_table(
                Table::alter()
                    .table(Rooms::Table)
                    .add_column(
                        ColumnDef::new(Rooms::OwnerId)
                            .string()
                            .not_null()
                            .default(""),
                    )
                    .add_column(
                        ColumnDef::new(Rooms::OwnerKind)
                            .string()
                            .not_null()
                            .default("user"),
                    )
                    .add_column(
                        ColumnDef::new(Rooms::OwnerUpdatedAt)
                            .timestamp_with_time_zone()
                            .null(),
                    )
                    .to_owned(),
            )
            .await?;
        let db = manager.get_connection();
        db.execute_unprepared(RESTORE_OWNER_ID).await?;
        db.execute_unprepared(
            "UPDATE rooms SET owner_updated_at = updated_at WHERE owner_updated_at IS NULL",
        )
        .await?;
        manager
            .create_index(
                Index::create()
                    .table(Rooms::Table)
                    .col(Rooms::OwnerId)
                    .col(Rooms::OwnerKind)
                    .name(OWNER_INDEX)
                    .to_owned(),
            )
            .await
    }
}
