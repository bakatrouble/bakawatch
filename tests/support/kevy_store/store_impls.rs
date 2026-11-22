//! Backend trait impls for [`KevyStore`](super::KevyStore): the admin
//! listing surface lives here; repositories and stores live in the child
//! modules [`repos`], [`rooms`], [`locks`], [`tokens`], and [`delete`].

use super::*;
use bakasync_api::routes::rest::admin_store::AdminBackend;
use bakasync_ws::realtime::state::OwnerKind;

#[path = "store_impls/delete.rs"]
mod delete;
#[path = "store_impls/locks.rs"]
mod locks;
#[path = "store_impls/repos.rs"]
mod repos;
#[path = "store_impls/rooms.rs"]
mod rooms;
#[path = "store_impls/tokens.rs"]
mod tokens;

#[allow(clippy::unused_async_trait_impl)] // in-memory fake of an async store trait; nothing to await.
impl AdminBackend for KevyStore {
    async fn list_accounts(&self) -> Result<Vec<StoredAccount>, String> {
        let uids = self.set_members(keys::user_index());
        let mut rows = Vec::with_capacity(uids.len());
        for uid in &uids {
            if let Some(row) = self.account_row(uid)? {
                rows.push(row);
            }
        }
        rows.sort_by(|a, b| {
            a.username
                .to_lowercase()
                .cmp(&b.username.to_lowercase())
                .then(a.uid.cmp(&b.uid))
        });
        Ok(rows)
    }
    async fn set_site_role(&self, uid: &str, role: &str) -> Result<(), String> {
        self.set_role(uid, role);
        Ok(())
    }
    async fn set_disabled(&self, uid: &str, disabled: bool) -> Result<(), String> {
        self.hset(
            &keys::user(uid),
            "disabled",
            if disabled { "true" } else { "false" },
        );
        Ok(())
    }
    async fn live_session_ids(&self, uid: &str) -> Result<Vec<String>, String> {
        Ok(self.session_ids(uid))
    }
    async fn forget_session(&self, uid: &str, sid: &str) -> Result<(), String> {
        self.session_forget(uid, sid);
        Ok(())
    }
    async fn append_audit(&self, entry_json: &str) -> Result<(), String> {
        self.append_audit(entry_json)
    }
    async fn list_room_states(&self) -> Result<Vec<RoomState>, String> {
        let ids = self.set_members(keys::room_index());
        Ok(ids
            .iter()
            .filter_map(|id| self.read_state("admin rooms", id))
            .collect())
    }
    async fn list_owned_room_states(&self, uid: &str) -> Result<Vec<RoomState>, String> {
        let ids = self.set_members(&keys::user_rooms(uid));
        Ok(ids
            .iter()
            .filter_map(|id| self.read_state("my rooms", id))
            .filter(|saved| saved.owner_kind == OwnerKind::User && saved.owner_id == uid)
            .collect())
    }
}
