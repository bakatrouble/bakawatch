//! Room-rename checks for the shared storage contract (SYNC-161): the
//! upgrade moves the record to a free slug and marks it permanent; taken
//! and unknown slugs refuse with nothing changed.

use super::contract::fail;
use super::{RoomRegistration, RoomRegistry};
use bakasync_domain::state::OwnerKind;

/// Rename section of [`super::contract::run_storage_contract`]: `uid`
/// owns the fixtures, `other` holds the taken slug.
pub async fn check_room_rename<R>(repo: &R, uid: &str, other: &str) -> Result<(), String>
where
    R: RoomRegistry,
    <R as RoomRegistry>::Error: std::fmt::Debug,
{
    repo.register_room(RoomRegistration {
        slug: "rename-src",
        owner_id: uid,
        owner_kind: OwnerKind::User,
        permanent: false,
        display_name: Some("Src"),
        now_ms: 1_700_000_000_010,
    })
    .await
    .map_err(|e| fail("rename_register", format!("{e:?}")))?;
    repo.register_room(RoomRegistration {
        slug: "rename-taken",
        owner_id: other,
        owner_kind: OwnerKind::User,
        permanent: true,
        display_name: None,
        now_ms: 1_700_000_000_011,
    })
    .await
    .map_err(|e| fail("rename_register", format!("{e:?}")))?;
    // A taken slug (case-insensitive) refuses and changes nothing.
    match repo
        .rename_room("rename-src", "Rename-Taken", 1_700_000_000_012)
        .await
        .map_err(|e| fail("rename_taken", format!("{e:?}")))?
    {
        crate::RenameOutcome::Taken => {}
        other => {
            return Err(fail(
                "rename_taken",
                format!("expected Taken, got {other:?}"),
            ));
        }
    }
    let src = repo
        .find_room("rename-src")
        .await
        .map_err(|e| fail("rename_taken", format!("{e:?}")))?
        .ok_or_else(|| fail("rename_taken", "refused rename must keep the source"))?;
    if src.room_id != "rename-src" || src.permanent {
        return Err(fail(
            "rename_taken",
            "refused rename must not touch the source",
        ));
    }
    // An unknown source renames nothing.
    match repo
        .rename_room("rename-missing", "rename-dst", 1_700_000_000_013)
        .await
        .map_err(|e| fail("rename_missing", format!("{e:?}")))?
    {
        crate::RenameOutcome::NotFound => {}
        other => {
            return Err(fail(
                "rename_missing",
                format!("expected NotFound, got {other:?}"),
            ));
        }
    }
    check_rename_upgrade(repo, uid).await
}

/// Upgrade half of [`check_room_rename`]: move the record, mark it
/// permanent, and verify the old slug frees and the owner list follows.
async fn check_rename_upgrade<R>(repo: &R, uid: &str) -> Result<(), String>
where
    R: RoomRegistry,
    <R as RoomRegistry>::Error: std::fmt::Debug,
{
    // The upgrade moves the record, marks it permanent, and frees the old
    // slug: the old name misses, the new one reads back, and the owner
    // list follows the move.
    match repo
        .rename_room("rename-src", "rename-dst", 1_700_000_000_014)
        .await
        .map_err(|e| fail("rename", format!("{e:?}")))?
    {
        crate::RenameOutcome::Renamed(state) => {
            if state.room_id != "rename-dst" || !state.permanent {
                return Err(fail(
                    "rename",
                    "moved record must carry the new id permanently",
                ));
            }
            if state.owner_id != uid || state.display_name.as_deref() != Some("Src") {
                return Err(fail("rename", "move must keep owner and name"));
            }
        }
        other => return Err(fail("rename", format!("expected Renamed, got {other:?}"))),
    }
    if repo
        .find_room("rename-src")
        .await
        .map_err(|e| fail("rename", format!("{e:?}")))?
        .is_some()
    {
        return Err(fail("rename", "old slug must stop resolving"));
    }
    let dst = repo
        .find_room("rename-dst")
        .await
        .map_err(|e| fail("rename", format!("{e:?}")))?
        .ok_or_else(|| fail("rename", "new slug missing"))?;
    if !dst.permanent {
        return Err(fail("rename", "upgraded room must be permanent"));
    }
    let mut owned: Vec<String> = repo
        .list_owned_rooms(uid)
        .await
        .map_err(|e| fail("rename", format!("{e:?}")))?
        .into_iter()
        .map(|s| s.room_id)
        .collect();
    owned.sort();
    if owned != ["contract-room", "contract-temp-old", "rename-dst"] {
        return Err(fail("rename", format!("unexpected owner list: {owned:?}")));
    }
    Ok(())
}
