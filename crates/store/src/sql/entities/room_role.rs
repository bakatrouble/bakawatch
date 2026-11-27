//! The `room_roles` table: one row per participant role of a room
//! (`roles` of the durable record). Cascades with its room.

use sea_orm::entity::prelude::*;

use bakawatch_schema::room::Role;

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq)]
#[sea_orm(table_name = "room_roles")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub slug: String,
    #[sea_orm(primary_key, auto_increment = false)]
    pub user_id: String,
    /// `owner`, `moderator`, or `guest`.
    pub role: Role,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    /// The room this role belongs to (`room_roles.slug` -> `rooms.slug`).
    #[sea_orm(
        belongs_to = "super::room::Entity",
        from = "Column::Slug",
        to = "super::room::Column::Slug"
    )]
    Room,
}

impl Related<super::room::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Room.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}

impl Model {
    /// The role row of `user_id` in `slug`.
    #[must_use]
    pub fn from_role(slug: &str, user_id: &str, role: Role) -> Self {
        Self {
            slug: slug.to_owned(),
            user_id: user_id.to_owned(),
            role,
        }
    }

    /// The user and role this row holds.
    #[must_use]
    pub fn into_pair(self) -> (String, Role) {
        (self.user_id, self.role)
    }
}
