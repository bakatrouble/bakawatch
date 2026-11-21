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
impl LockBackend for KevyStore {
    type Error = String;
    async fn try_acquire(&self, key: &str, token: &str, ttl_secs: u64) -> Result<bool, String> {
        let ttl = ttl_secs.to_string();
        let got: Option<String> = cv(self.cmd(&["SET", key, token, "EX", &ttl, "NX"])?)?;
        Ok(got.is_some())
    }
    async fn renew(&self, key: &str, token: &str, ttl_secs: u64) -> Result<bool, String> {
        let renewed = self.eval_int(RENEW_SCRIPT, &[key], &[token, &ttl_secs.to_string()])? == 1;
        if renewed {
            self.renews.fetch_add(1, Ordering::SeqCst);
        }
        Ok(renewed)
    }
    async fn release(&self, key: &str, token: &str) -> Result<(), String> {
        self.eval_int(RELEASE_SCRIPT, &[key], &[token])?;
        Ok(())
    }
}
impl LeaseBackend for KevyStore {
    async fn write_lease(&self, key: &str, token: &str, ttl_secs: u64) -> Result<(), String> {
        self.set_ex(key, token, ttl_secs);
        Ok(())
    }
    async fn lease_owner(&self, key: &str) -> Result<Option<String>, String> {
        Ok(self.get(key))
    }
    async fn renew_lease(&self, key: &str, token: &str, ttl_secs: u64) -> Result<bool, String> {
        LockBackend::renew(self, key, token, ttl_secs).await
    }
    async fn release_lease(&self, key: &str, token: &str) -> Result<(), String> {
        LockBackend::release(self, key, token).await
    }
    async fn track_pending(&self, member: &str, set_ttl_secs: u64) -> Result<(), String> {
        let ttl = set_ttl_secs.to_string();
        self.eval_int(
            TRACK_SCRIPT,
            &[keys::ytdlp_pending_resolves()],
            &[member, &ttl],
        )?;
        Ok(())
    }
    async fn untrack_pending(&self, member: &str) -> Result<(), String> {
        self.eval_int(UNTRACK_SCRIPT, &[keys::ytdlp_pending_resolves()], &[member])?;
        Ok(())
    }
    async fn pending_members(&self) -> Result<Vec<String>, String> {
        Ok(self.set_members(keys::ytdlp_pending_resolves()))
    }
}
impl NegCacheBackend for KevyStore {
    type Error = String;
    async fn read_failure(&self, hash: &str) -> Result<Option<String>, String> {
        Ok(self.get(&keys::ytdlp_neg(hash)))
    }
    async fn write_failure(&self, hash: &str, reason: &str) -> Result<(), String> {
        self.set_ex(&keys::ytdlp_neg(hash), reason, YTDLP_NEG_TTL_SECS);
        Ok(())
    }
}
impl DeleteStore for KevyStore {
    type Error = String;
    async fn load_state(&self, room_id: &str) -> Result<Option<RoomState>, String> {
        self.get(&keys::room_state(room_id))
            .map(|json| serde_json::from_str(&json).map_err(|_| "corrupt room state".to_owned()))
            .transpose()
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
    async fn smembers(&self, key: &str) -> Result<Vec<String>, String> {
        Ok(self.set_members(key))
    }
    async fn get_raw(&self, key: &str) -> Result<Option<String>, String> {
        Ok(self.get(key))
    }
    async fn take_room_previews(&self, room_id: &str) -> Result<Vec<String>, String> {
        let index_key = keys::playlist_room_previews(room_id);
        cv(self.eval(SWEEP_PREVIEWS_SCRIPT, &[index_key.as_str()], &[]))
    }
    async fn take_room_media(&self, room_id: &str) -> Result<Vec<String>, String> {
        let ids_key = keys::local_media_room_ids(room_id);
        cv(self.eval(SWEEP_MEDIA_SCRIPT, &[ids_key.as_str()], &[room_id]))
    }
    async fn delete_keys(&self, room_keys: &[String]) -> Result<(), String> {
        for key in room_keys {
            self.del(key);
        }
        Ok(())
    }
    async fn remove_from_index(&self, room_id: &str, owner: Option<&str>) -> Result<(), String> {
        self.srem(keys::room_index(), room_id);
        if let Some(uid) = owner {
            self.srem(&keys::user_rooms(uid), room_id);
        }
        Ok(())
    }
    async fn remove_from_pending(&self, room_id: &str) -> Result<(), String> {
        self.cmd(&["ZREM", keys::room_pending_prunes(), room_id])?;
        Ok(())
    }
    async fn append_audit(&self, entry_json: &str) -> Result<(), String> {
        self.append_audit(entry_json)
    }
}
#[async_trait]
impl PreviewStore for KevyStore {
    async fn put_preview(
        &self,
        key: String,
        value: String,
        ttl: u64,
        room: &str,
        pid: &str,
    ) -> Result<(), String> {
        let index_key = keys::playlist_room_previews(room);
        let ttl = ttl.to_string();
        cv::<i64>(self.eval(
            SAVE_PREVIEW_SCRIPT,
            &[key.as_str(), index_key.as_str()],
            &[value.as_str(), &ttl, pid],
        ))?;
        Ok(())
    }
    async fn get_preview(&self, key: &str) -> Result<Option<String>, String> {
        Ok(self.get(key))
    }
}

/// SYNC-162 repositories over the same commands and scripts: the shared
/// contract suite runs against this backend.
impl bakasync_store::AccountRepo for KevyStore {
    type Error = String;
    async fn create_account(
        &self,
        username: &str,
        password_hash: &str,
    ) -> Result<bakasync_api::auth::accounts::RegisterOutcome, String> {
        register_account(self, username, password_hash).await
    }
    async fn find_by_username(
        &self,
        username: &str,
    ) -> Result<Option<StoredAccount>, String> {
        find_account_by_name(self, username).await
    }
    async fn find_by_uid(&self, uid: &str) -> Result<Option<StoredAccount>, String> {
        self.account_row(uid)
    }
    async fn set_disabled(&self, uid: &str, disabled: bool) -> Result<(), String> {
        self.hset(
            &keys::user(uid),
            "disabled",
            if disabled { "true" } else { "false" },
        );
        Ok(())
    }
    async fn password_hash(&self, uid: &str) -> Result<Option<String>, String> {
        Ok(self.account_row(uid)?.map(|row| row.password_hash))
    }
    async fn set_password_hash(&self, uid: &str, hash: &str) -> Result<(), String> {
        self.hset(&keys::user(uid), "password_hash", hash);
        Ok(())
    }
    async fn set_display_name(&self, uid: &str, name: Option<&str>) -> Result<(), String> {
        self.hset(&keys::user(uid), "displayName", name.unwrap_or(""));
        Ok(())
    }
    async fn delete_account(&self, uid: &str) -> Result<bool, String> {
        let Some(row) = self.account_row(uid)? else {
            return Ok(false);
        };
        for m in self.set_members(&format!("user:{uid}:oidc")) {
            self.del(&m);
        }
        self.del(&keys::user_name(&row.username));
        self.del(&keys::user_identities(uid));
        self.del(&format!("user:{uid}:oidc"));
        self.del(&keys::user_sessions(uid));
        self.del(&keys::user_rooms(uid));
        self.srem(keys::user_index(), uid);
        self.del(&keys::user(uid));
        Ok(true)
    }
}

impl bakasync_store::IdentityRepo for KevyStore {
    type Error = String;
    async fn find_identity(
        &self,
        provider: &str,
        sub: &str,
    ) -> Result<Option<String>, String> {
        OidcStore::lookup_identity(self, provider, sub).await
    }
    async fn link_identity(
        &self,
        provider: &str,
        sub: &str,
        uid: &str,
    ) -> Result<bakasync_api::auth::oidc_link::LinkOutcome, String> {
        OidcLinkStore::link_identity(self, provider, sub, uid).await
    }
    async fn unlink_identity(
        &self,
        provider: &str,
        uid: &str,
    ) -> Result<bakasync_api::auth::oidc_link::UnlinkOutcome, String> {
        OidcLinkStore::unlink_identity(self, provider, uid).await
    }
    async fn list_identities(&self, uid: &str) -> Result<Vec<String>, String> {
        OidcStore::load_identities(self, uid).await
    }
}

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
        let mut state =
            bakasync_ws::realtime::state::create_room_state(&slug, reg.owner_id, reg.owner_kind, reg.now_ms);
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
        use bakasync_store::RENAME_ROOM_SCRIPT;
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
        fresh.room_id = new_slug.to_owned();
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

impl bakasync_store::AuditLog for KevyStore {
    type Error = String;
    async fn append_audit(&self, entry_json: &str) -> Result<(), String> {
        AdminBackend::append_audit(self, entry_json).await
    }
    async fn list_audit(&self, offset: usize, limit: usize) -> Result<Vec<String>, String> {
        let entries = self.audit_entries();
        Ok(entries
            .into_iter()
            .skip(offset)
            .take(limit)
            .collect())
    }
}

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

impl bakasync_api::routes::rest::playlist_store::PlaylistStore for KevyStore {
    async fn save_state(
        &self,
        state: &bakasync_ws::realtime::state::RoomState,
    ) -> Result<(), String> {
        let json =
            serde_json::to_string(state).map_err(|_| "room state serializes".to_owned())?;
        self.set(&keys::room_state(&state.room_id), &json);
        Ok(())
    }
    async fn load_preview(
        &self,
        preview_id: &str,
    ) -> Result<
        Option<bakasync_ws::realtime::playlist_preview::PreviewRecord>,
        String,
    > {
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
