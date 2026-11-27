//! Room-rename checks for the shared storage contract: the rename moves the
//! record to a free slug and marks it permanent; taken and unknown slugs
//! refuse with nothing changed.

use bakawatch_schema::instant::from_unix_millis;
use bakawatch_schema::room::OwnerKind;

use crate::repos::rooms::RoomRegistration;
use crate::sql::SqlStore;

use super::fail;

impl SqlStore {
    /// Rename section of [`run_storage_contract`](super::run_storage_contract):
    /// `uid` owns the fixtures, `other` holds the taken slug.
    pub(super) async fn check_room_rename(&self, uid: &str, other: &str) -> Result<(), String> {
        self.claim_room(RoomRegistration {
            slug: "rename-src",
            creator_id: uid,
            creator_kind: OwnerKind::User,
            permanent: false,
            display_name: Some("Src"),
            now_ms: 1_700_000_000_010,
        })
        .await
        .map_err(|e| fail("rename_register", format!("{e:?}")))?;
        self.claim_room(RoomRegistration {
            slug: "rename-taken",
            creator_id: other,
            creator_kind: OwnerKind::User,
            permanent: true,
            display_name: None,
            now_ms: 1_700_000_000_011,
        })
        .await
        .map_err(|e| fail("rename_register", format!("{e:?}")))?;
        // A taken slug (case-insensitive) refuses and changes nothing.
        match self
            .rename_room(
                "rename-src",
                "Rename-Taken",
                from_unix_millis(1_700_000_000_012),
            )
            .await
            .map_err(|e| fail("rename_taken", format!("{e:?}")))?
        {
            crate::repos::rooms::RenameOutcome::Taken => {}
            other => {
                return Err(fail(
                    "rename_taken",
                    format!("expected Taken, got {other:?}"),
                ));
            }
        }
        let src = self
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
        match self
            .rename_room(
                "rename-missing",
                "rename-dst",
                from_unix_millis(1_700_000_000_013),
            )
            .await
            .map_err(|e| fail("rename_missing", format!("{e:?}")))?
        {
            crate::repos::rooms::RenameOutcome::NotFound => {}
            other => {
                return Err(fail(
                    "rename_missing",
                    format!("expected NotFound, got {other:?}"),
                ));
            }
        }
        self.check_rename_upgrade(uid).await
    }

    /// Rename half of [`Self::check_room_rename`]: move the record, mark it
    /// permanent, and verify the source slug frees and the owner list follows.
    async fn check_rename_upgrade(&self, uid: &str) -> Result<(), String> {
        // The rename moves the record, marks it permanent, and frees the source
        // slug: the source name misses, the new one reads back, and the owner
        // list follows the move.
        match self
            .rename_room(
                "rename-src",
                "rename-dst",
                from_unix_millis(1_700_000_000_014),
            )
            .await
            .map_err(|e| fail("rename", format!("{e:?}")))?
        {
            crate::repos::rooms::RenameOutcome::Renamed(state) => {
                if state.room_id != "rename-dst" || !state.permanent {
                    return Err(fail(
                        "rename",
                        "moved record must carry the new id permanently",
                    ));
                }
                if !state.is_owner(uid) || state.display_name.as_deref() != Some("Src") {
                    return Err(fail("rename", "move must keep the owner and name"));
                }
            }
            other => return Err(fail("rename", format!("expected Renamed, got {other:?}"))),
        }
        if self
            .find_room("rename-src")
            .await
            .map_err(|e| fail("rename", format!("{e:?}")))?
            .is_some()
        {
            return Err(fail("rename", "old slug must stop resolving"));
        }
        let dst = self
            .find_room("rename-dst")
            .await
            .map_err(|e| fail("rename", format!("{e:?}")))?
            .ok_or_else(|| fail("rename", "new slug missing"))?;
        if !dst.permanent {
            return Err(fail("rename", "upgraded room must be permanent"));
        }
        let mut owned: Vec<String> = self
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

    /// Concurrent section: many tasks claim a room and rename it at once on one
    /// store. Every claim and every rename must complete; a busy refusal from
    /// SQLite is a failure here.
    pub(super) async fn check_concurrent_renames(
        &self,
        tag: &str,
        rooms: usize,
    ) -> Result<(), String> {
        let mut tasks = Vec::with_capacity(rooms);
        for i in 0..rooms {
            let store = self.clone();
            let tag = tag.to_owned();
            tasks.push(tokio::spawn(async move {
                let src = format!("{tag}-src-{i}");
                let dst = format!("{tag}-dst-{i}");
                let claimed = store
                    .claim_room(RoomRegistration {
                        slug: &src,
                        creator_id: "conc-owner",
                        creator_kind: OwnerKind::User,
                        permanent: false,
                        display_name: None,
                        now_ms: 1_700_000_000_100,
                    })
                    .await
                    .map_err(|e| fail("concurrent_claim", format!("{e:?}")))?;
                if claimed.is_none() {
                    return Err(fail("concurrent_claim", format!("{src} was not claimed")));
                }
                match store
                    .rename_room(&src, &dst, from_unix_millis(1_700_000_000_101))
                    .await
                    .map_err(|e| fail("concurrent_rename", format!("{e:?}")))?
                {
                    crate::repos::rooms::RenameOutcome::Renamed(_) => Ok(()),
                    other => Err(fail(
                        "concurrent_rename",
                        format!("{src}: expected Renamed, got {other:?}"),
                    )),
                }
            }));
        }
        for task in tasks {
            task.await.map_err(|e| fail("concurrent_task", e))??;
        }
        Ok(())
    }
}
