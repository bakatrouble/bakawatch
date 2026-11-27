//! Durable room writes inside one transaction each.
//!
//! [`update_room`] fences on `rooms.revision` as its first statement, then
//! writes only what changed against the record it was given: the room row's
//! changed columns, the roles that changed, and the playlist items that
//! changed. A reorder rewrites positions only. An item's chapter and segment
//! rows are replaced only when that item's lists changed. Removed items
//! cascade to their chapter and segment rows through the foreign keys.

use std::collections::{BTreeMap, HashMap, HashSet};

use sea_orm::entity::prelude::*;
use sea_orm::{Condition, Set};

use bakawatch_schema::room::{DurableItem, DurableRoom, Role};

use super::SqlStore;
use super::SqlStoreError;
use super::entities::{playlist_chapter, playlist_item, playlist_segment, room, room_role};
use super::is_unique_violation;
use super::room_load::DurableRow;

/// Set the active-model fields whose values differ between `old` and `new`.
macro_rules! set_changed {
    ($am:ident, $old:ident, $new:ident; $($field:ident),+ $(,)?) => {
        $(
            if $old.$field != $new.$field {
                $am.$field = Set($new.$field.clone());
            }
        )+
    };
}

impl SqlStore {
    /// The room's identity and settings columns that changed.
    fn settings_changes(old: &room::Model, new: &room::Model) -> room::ActiveModel {
        let mut am = room::ActiveModel {
            ..Default::default()
        };
        set_changed!(am, old, new;
            owner_id, owner_kind, owner_updated_at, creator_id, creator_kind, youtube_iframe,
            sponsor_block, display_name, permanent, empty_since,
        );
        am
    }

    /// The room's join-password, admission, role, and timestamp columns that changed.
    fn security_changes(old: &room::Model, new: &room::Model, am: &mut room::ActiveModel) {
        set_changed!(am, old, new;
            join_password_enabled, join_password_updated_at, join_password_hash, join_password_salt,
            admission_version, default_join_role, revision, created_at, updated_at,
        );
    }

    /// Insert a new room with its children. `Ok(false)` when the slug is taken
    /// (the unique violation rolls nothing back by itself: the caller's
    /// transaction is discarded on `false`).
    pub(crate) async fn insert_room<C: ConnectionTrait>(
        txn: &C,
        record: &DurableRoom,
    ) -> Result<bool, SqlStoreError> {
        let row = room::Model::from_record(record, 0);
        match room::Entity::insert(room::ActiveModel::from(row))
            .exec(txn)
            .await
        {
            Ok(_) => {}
            Err(err) if is_unique_violation(&err) => return Ok(false),
            Err(err) => return Err(err.into()),
        }
        Self::insert_roles(txn, &Self::role_models(record)).await?;
        for (position, item) in record.playlist.iter().enumerate() {
            Self::insert_item(txn, &record.room_id, position, item).await?;
        }
        Ok(true)
    }

    /// Replace the room's durable state when its revision is still `loaded`'s.
    /// Returns `false` when another writer moved the revision (nothing written).
    pub(crate) async fn update_room<C: ConnectionTrait>(
        txn: &C,
        loaded: &DurableRow,
        next: &DurableRoom,
    ) -> Result<bool, SqlStoreError> {
        let old = room::Model::from_record(&loaded.record, loaded.revision);
        let new = room::Model::from_record(next, loaded.revision.saturating_add(1));
        let mut am = Self::settings_changes(&old, &new);
        Self::security_changes(&old, &new, &mut am);
        let result = room::Entity::update_many()
            .set(am)
            .filter(room::Column::Slug.eq(next.room_id.clone()))
            .filter(room::Column::Revision.eq(loaded.revision))
            .exec(txn)
            .await?;
        if result.rows_affected != 1 {
            return Ok(false);
        }
        Self::diff_roles(txn, &next.room_id, &loaded.record.roles, &next.roles).await?;
        Self::diff_items(txn, &next.room_id, &loaded.record.playlist, &next.playlist).await?;
        Ok(true)
    }

    /// Delete the room row; its children go with it through the foreign keys.
    pub(crate) async fn delete_room<C: ConnectionTrait>(
        txn: &C,
        slug: &str,
    ) -> Result<u64, SqlStoreError> {
        Ok(room::Entity::delete_by_id(slug.to_owned())
            .exec(txn)
            .await?
            .rows_affected)
    }

    async fn insert_roles<C: ConnectionTrait>(
        txn: &C,
        rows: &[room_role::Model],
    ) -> Result<(), SqlStoreError> {
        if rows.is_empty() {
            return Ok(());
        }
        let active = rows.iter().cloned().map(room_role::ActiveModel::from);
        room_role::Entity::insert_many(active).exec(txn).await?;
        Ok(())
    }

    /// Insert one item with its chapter and segment rows.
    async fn insert_item<C: ConnectionTrait>(
        txn: &C,
        slug: &str,
        position: usize,
        item: &DurableItem,
    ) -> Result<(), SqlStoreError> {
        let row = playlist_item::Model::from_item(slug, position, item);
        playlist_item::Entity::insert(playlist_item::ActiveModel::from(row))
            .exec(txn)
            .await?;
        Self::insert_chapters(txn, slug, &item.id, item).await?;
        Self::insert_segments(txn, slug, &item.id, item).await
    }

    async fn insert_chapters<C: ConnectionTrait>(
        txn: &C,
        slug: &str,
        item_id: &str,
        item: &DurableItem,
    ) -> Result<(), SqlStoreError> {
        let rows: Vec<_> = item
            .chapters
            .iter()
            .enumerate()
            .map(|(ord, chapter)| {
                playlist_chapter::Model::from_chapter(slug, item_id, ord, chapter)
            })
            .collect();
        if rows.is_empty() {
            return Ok(());
        }
        playlist_chapter::Entity::insert_many(
            rows.into_iter().map(playlist_chapter::ActiveModel::from),
        )
        .exec(txn)
        .await?;
        Ok(())
    }

    async fn insert_segments<C: ConnectionTrait>(
        txn: &C,
        slug: &str,
        item_id: &str,
        item: &DurableItem,
    ) -> Result<(), SqlStoreError> {
        let rows: Vec<_> = item
            .sponsor_segments
            .iter()
            .enumerate()
            .map(|(ord, segment)| {
                playlist_segment::Model::from_segment(slug, item_id, ord, segment)
            })
            .collect();
        if rows.is_empty() {
            return Ok(());
        }
        playlist_segment::Entity::insert_many(
            rows.into_iter().map(playlist_segment::ActiveModel::from),
        )
        .exec(txn)
        .await?;
        Ok(())
    }

    /// Roles: delete the removed users, insert the new ones, update the changed.
    async fn diff_roles<C: ConnectionTrait>(
        txn: &C,
        slug: &str,
        old: &BTreeMap<String, Role>,
        new: &BTreeMap<String, Role>,
    ) -> Result<(), SqlStoreError> {
        let removed: Vec<String> = old
            .keys()
            .filter(|user| !new.contains_key(*user))
            .cloned()
            .collect();
        if !removed.is_empty() {
            room_role::Entity::delete_many()
                .filter(room_role::Column::Slug.eq(slug.to_owned()))
                .filter(room_role::Column::UserId.is_in(removed))
                .exec(txn)
                .await?;
        }
        let mut added = Vec::new();
        for (user, role) in new {
            match old.get(user) {
                None => added.push(room_role::Model {
                    slug: slug.to_owned(),
                    user_id: user.clone(),
                    role: *role,
                }),
                Some(prev) if prev != role => {
                    room_role::Entity::update_many()
                        .set(room_role::ActiveModel {
                            role: Set(*role),
                            ..Default::default()
                        })
                        .filter(room_role::Column::Slug.eq(slug.to_owned()))
                        .filter(room_role::Column::UserId.eq(user.clone()))
                        .exec(txn)
                        .await?;
                }
                Some(_) => {}
            }
        }
        Self::insert_roles(txn, &added).await
    }

    /// Items: delete the removed, insert the new, update the changed ones, and
    /// rewrite positions for the moved ones. Chapter and segment rows follow
    /// their own item and change only with it.
    async fn diff_items<C: ConnectionTrait>(
        txn: &C,
        slug: &str,
        old: &[DurableItem],
        new: &[DurableItem],
    ) -> Result<(), SqlStoreError> {
        let new_ids: HashSet<&str> = new.iter().map(|item| item.id.as_str()).collect();
        let removed: Vec<String> = old
            .iter()
            .filter(|item| !new_ids.contains(item.id.as_str()))
            .map(|item| item.id.clone())
            .collect();
        if !removed.is_empty() {
            playlist_item::Entity::delete_many()
                .filter(playlist_item::Column::Slug.eq(slug.to_owned()))
                .filter(playlist_item::Column::ItemId.is_in(removed))
                .exec(txn)
                .await?;
        }
        let old_by_id: HashMap<&str, (usize, &DurableItem)> = old
            .iter()
            .enumerate()
            .map(|(index, item)| (item.id.as_str(), (index, item)))
            .collect();
        for (position, item) in new.iter().enumerate() {
            match old_by_id.get(item.id.as_str()) {
                None => Self::insert_item(txn, slug, position, item).await?,
                Some((old_position, prev)) => {
                    Self::update_item(txn, slug, position, *old_position, prev, item).await?;
                }
            }
        }
        Ok(())
    }

    /// Update one existing item: its row when a column changed, only its
    /// position when it moved, and its chapter and segment rows when those changed.
    async fn update_item<C: ConnectionTrait>(
        txn: &C,
        slug: &str,
        position: usize,
        old_position: usize,
        prev: &DurableItem,
        item: &DurableItem,
    ) -> Result<(), SqlStoreError> {
        let old_model = playlist_item::Model::from_item(slug, 0, prev);
        let new_model = playlist_item::Model::from_item(slug, 0, item);
        if old_model != new_model {
            Self::write_item_columns(txn, slug, &item.id, Self::item_set(new_model, position))
                .await?;
        } else if old_position != position {
            Self::write_item_columns(
                txn,
                slug,
                &item.id,
                playlist_item::ActiveModel {
                    position: Set(i64::try_from(position).unwrap_or(i64::MAX)),
                    ..Default::default()
                },
            )
            .await?;
        }
        if prev.chapters != item.chapters {
            playlist_chapter::Entity::delete_many()
                .filter(playlist_chapter::Column::Slug.eq(slug.to_owned()))
                .filter(playlist_chapter::Column::ItemId.eq(item.id.clone()))
                .exec(txn)
                .await?;
            Self::insert_chapters(txn, slug, &item.id, item).await?;
        }
        if prev.sponsor_segments != item.sponsor_segments {
            playlist_segment::Entity::delete_many()
                .filter(playlist_segment::Column::Slug.eq(slug.to_owned()))
                .filter(playlist_segment::Column::ItemId.eq(item.id.clone()))
                .exec(txn)
                .await?;
            Self::insert_segments(txn, slug, &item.id, item).await?;
        }
        Ok(())
    }

    /// Every column of an item as `Set`: an update applies only `Set` values,
    /// and a model converted with `ActiveModel::from` marks its fields unchanged.
    fn item_set(model: playlist_item::Model, position: usize) -> playlist_item::ActiveModel {
        playlist_item::ActiveModel {
            position: Set(i64::try_from(position).unwrap_or(i64::MAX)),
            name: Set(model.name),
            source_kind: Set(model.source_kind),
            source_url: Set(model.source_url),
            duration_seconds: Set(model.duration_seconds),
            duration_ms: Set(model.duration_ms),
            thumbnail_url: Set(model.thumbnail_url),
            author: Set(model.author),
            imported_from_playlist_id: Set(model.imported_from_playlist_id),
            local_media_id: Set(model.local_media_id),
            local_mime_type: Set(model.local_mime_type),
            local_size_bytes: Set(model.local_size_bytes),
            local_origin_user_id: Set(model.local_origin_user_id),
            ..Default::default()
        }
    }

    async fn write_item_columns<C: ConnectionTrait>(
        txn: &C,
        slug: &str,
        item_id: &str,
        am: playlist_item::ActiveModel,
    ) -> Result<(), SqlStoreError> {
        playlist_item::Entity::update_many()
            .set(am)
            .filter(
                Condition::all()
                    .add(playlist_item::Column::Slug.eq(slug.to_owned()))
                    .add(playlist_item::Column::ItemId.eq(item_id.to_owned())),
            )
            .exec(txn)
            .await?;
        Ok(())
    }
}
