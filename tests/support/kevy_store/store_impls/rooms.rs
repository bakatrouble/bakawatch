//! Room registry, audit log, and the playlist/save-state stores over
//! [`KevyStore`](super::super::KevyStore).

use super::*;
use bakasync_api::routes::rest::admin_store::AdminBackend;
use bakasync_store::RENAME_ROOM_SCRIPT;
use bakasync_ws::realtime::identity::verify_secret;
use bakasync_ws::realtime::state::OwnerKind;

#[allow(clippy::unused_async_trait_impl)] // in-memory fake of an async store trait; nothing to await.
impl bakasync_store::RoomRegistry for KevyStore {
    type Error = String;
    async fn register_room(
        &self,
        reg: bakasync_store::RoomRegistration<'_>,
    ) -> Result<Option<RoomState>, String> {
        // Same shape as the Valkey claim: normalized slug, state JSON,
        // `room:index`, and the owner's `user:{uid}:rooms` member.
        let slug = reg.slug.trim().to_lowercase();
        if slug.is_empty() || slug.len() > 128 {
            return Ok(None);
        }
        if self.has_key(&keys::room_state(&slug)) {
            return Ok(None);
        }
        let mut state = bakasync_ws::realtime::state::create_room_state(
            &slug,
            reg.owner_id,
            reg.owner_kind,
            reg.now_ms,
        );
        state.permanent = reg.permanent;
        state.display_name = reg.display_name.map(str::to_owned);
        self.set(
            &keys::room_state(&slug),
            &serde_json::to_string(&state).map_err(|err| err.to_string())?,
        );
        self.sadd(keys::room_index(), &slug);
        if reg.owner_kind == OwnerKind::User {
            self.sadd(&keys::user_rooms(reg.owner_id), &slug);
        }
        Ok(Some(state))
    }
    async fn find_room(&self, slug: &str) -> Result<Option<RoomState>, String> {
        Ok(match self.get(&keys::room_state(slug)) {
            None => None,
            Some(json) => Some(serde_json::from_str(&json).map_err(|_| "corrupt room state")?),
        })
    }
    async fn list_owned_rooms(&self, uid: &str) -> Result<Vec<RoomState>, String> {
        let ids = self.set_members(&keys::user_rooms(uid));
        Ok(ids
            .iter()
            .filter_map(|id| self.read_state("my rooms", id))
            .filter(|saved| saved.owner_kind == OwnerKind::User && saved.owner_id == uid)
            .collect())
    }
    async fn remove_room(&self, room_id: &str) -> Result<(), String> {
        let owner = self
            .get(&keys::room_state(room_id))
            .and_then(|json| serde_json::from_str::<RoomState>(&json).ok())
            .filter(|state| state.owner_kind == OwnerKind::User)
            .map(|state| state.owner_id);
        self.srem(keys::room_index(), room_id);
        if let Some(uid) = owner {
            self.srem(&keys::user_rooms(&uid), room_id);
        }
        self.del(&keys::room_state(room_id));
        Ok(())
    }
    async fn rename_room(
        &self,
        old_slug: &str,
        new_slug: &str,
        now_ms: i64,
    ) -> Result<bakasync_store::RenameOutcome, String> {
        // Same move as the Valkey backend, through the production script
        // (taken/not-found covered here without a live server).
        let old_slug = old_slug.trim().to_lowercase();
        let new_slug = new_slug.trim().to_lowercase();
        if old_slug.is_empty() || old_slug.len() > 128 {
            return Ok(bakasync_store::RenameOutcome::NotFound);
        }
        if new_slug.is_empty() || new_slug.len() > 128 {
            return Ok(bakasync_store::RenameOutcome::Taken);
        }
        let Some(raw) = self.get(&keys::room_state(&old_slug)) else {
            return Ok(bakasync_store::RenameOutcome::NotFound);
        };
        let mut fresh: RoomState = serde_json::from_str(&raw).map_err(|_| "corrupt room state")?;
        if old_slug == new_slug {
            return Ok(bakasync_store::RenameOutcome::Renamed(fresh.into()));
        }
        fresh.room_id = new_slug.clone();
        fresh.permanent = true;
        fresh.updated_at = now_ms;
        fresh.revision = fresh.revision.saturating_add(1);
        let json = serde_json::to_string(&fresh).map_err(|err| err.to_string())?;
        let owner_key =
            (fresh.owner_kind == OwnerKind::User).then(|| keys::user_rooms(&fresh.owner_id));
        let owner_set = owner_key.as_deref().unwrap_or("");
        let moved: i64 = cv(self.eval(
            RENAME_ROOM_SCRIPT,
            &[
                keys::room_state(&old_slug).as_str(),
                keys::room_state(&new_slug).as_str(),
                keys::room_index(),
                owner_set,
                keys::room_identity(&old_slug).as_str(),
                keys::room_identity(&new_slug).as_str(),
                keys::room_presence(&old_slug).as_str(),
                keys::room_presence(&new_slug).as_str(),
                keys::room_pending_prunes(),
                keys::playlist_room_previews(&old_slug).as_str(),
                keys::playlist_room_previews(&new_slug).as_str(),
                keys::local_media_room_ids(&old_slug).as_str(),
                keys::local_media_room_ids(&new_slug).as_str(),
                keys::viewer_room_members(&old_slug).as_str(),
                keys::viewer_room_members(&new_slug).as_str(),
            ],
            &[old_slug.as_str(), new_slug.as_str(), json.as_str()],
        ))?;
        Ok(match moved {
            1 => bakasync_store::RenameOutcome::Renamed(fresh.into()),
            0 => bakasync_store::RenameOutcome::Taken,
            _ => bakasync_store::RenameOutcome::NotFound,
        })
    }
    async fn sweep_candidates(&self, empty_older_than_ms: i64) -> Result<Vec<RoomState>, String> {
        let ids = self.set_members(keys::room_index());
        Ok(ids
            .iter()
            .filter_map(|id| self.read_state("sweep", id))
            .filter(|state| {
                state
                    .empty_since_ms
                    .is_some_and(|since| since <= empty_older_than_ms)
            })
            .collect())
    }
}

#[allow(clippy::unused_async_trait_impl)] // in-memory fake of an async store trait; nothing to await.
impl bakasync_store::AuditLog for KevyStore {
    type Error = String;
    async fn append_audit(&self, entry_json: &str) -> Result<(), String> {
        AdminBackend::append_audit(self, entry_json).await
    }
    async fn list_audit(&self, offset: usize, limit: usize) -> Result<Vec<String>, String> {
        let entries = self.audit_entries();
        Ok(entries.into_iter().skip(offset).take(limit).collect())
    }
}

#[allow(clippy::unused_async_trait_impl)] // in-memory fake of an async store trait; nothing to await.
impl bakasync_ws::realtime::store::SaveRoomState for KevyStore {
    type Error = String;
    async fn save_room_state(&self, state: &RoomState) -> Result<(), String> {
        self.set(
            &keys::room_state(&state.room_id),
            &serde_json::to_string(state).map_err(|err| err.to_string())?,
        );
        Ok(())
    }
}

#[allow(clippy::unused_async_trait_impl)] // in-memory fake of an async store trait; nothing to await.
impl bakasync_api::routes::rest::playlist_access::PlaylistAuthStore for KevyStore {
    type Error = String;
    async fn load_state(
        &self,
        room_id: &str,
    ) -> Result<Option<bakasync_ws::realtime::state::RoomState>, String> {
        Ok(self.read_state("playlist rest", room_id))
    }
    async fn identity_matches(
        &self,
        room_id: &str,
        uid: &str,
        secret: &str,
    ) -> Result<bool, String> {
        let hash = self.hget(&keys::room_identity(room_id), uid);
        Ok(hash.is_some_and(|hash| verify_secret(secret, &hash)))
    }
}

#[allow(clippy::unused_async_trait_impl)] // in-memory fake of an async store trait; nothing to await.
impl bakasync_api::routes::rest::playlist_store::PlaylistStore for KevyStore {
    async fn save_state(
        &self,
        state: &bakasync_ws::realtime::state::RoomState,
    ) -> Result<(), String> {
        let json = serde_json::to_string(state).map_err(|_| "room state serializes".to_owned())?;
        self.set(&keys::room_state(&state.room_id), &json);
        Ok(())
    }
    async fn load_preview(
        &self,
        preview_id: &str,
    ) -> Result<Option<bakasync_ws::realtime::playlist_preview::PreviewRecord>, String> {
        self.get(&keys::playlist_preview(preview_id))
            .map(|json| {
                serde_json::from_str(&json).map_err(|_| "corrupt preview record".to_owned())
            })
            .transpose()
    }
    async fn resolve_media(
        &self,
        _serve: &bakasync_api::config::ServeConfig,
        _url: &str,
        _name: Option<&str>,
    ) -> Option<Result<bakasync_media::resolve::ResolvedMedia, String>> {
        // The in-process fake never resolves: items stay `resolving`, exactly
        // like the WS Fake backend.
        None
    }
}
