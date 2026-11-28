//! `m20261201_000001_cohost_role`: the `moderator` room role becomes `cohost`.
//!
//! The role is stored as text in `room_roles.role` and in
//! `rooms.default_join_role`, so only the values change, not the columns.
//! `down` maps them back.

use sea_orm_migration::prelude::*;

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &'static str {
        "m20261201_000001_cohost_role"
    }
}

const UP_ROOM_ROLES: &str = "UPDATE room_roles SET role = 'cohost' WHERE role = 'moderator'";
const UP_DEFAULT_JOIN: &str =
    "UPDATE rooms SET default_join_role = 'cohost' WHERE default_join_role = 'moderator'";
const DOWN_ROOM_ROLES: &str = "UPDATE room_roles SET role = 'moderator' WHERE role = 'cohost'";
const DOWN_DEFAULT_JOIN: &str =
    "UPDATE rooms SET default_join_role = 'moderator' WHERE default_join_role = 'cohost'";

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let db = manager.get_connection();
        db.execute_unprepared(UP_ROOM_ROLES).await?;
        db.execute_unprepared(UP_DEFAULT_JOIN).await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let db = manager.get_connection();
        db.execute_unprepared(DOWN_ROOM_ROLES).await?;
        db.execute_unprepared(DOWN_DEFAULT_JOIN).await?;
        Ok(())
    }
}
