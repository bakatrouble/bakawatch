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
