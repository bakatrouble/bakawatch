//! In-memory viewer backend for tests (no network, fake clock).
//!
//! Split from `mod.rs` to keep both files under the 400-line cap.
//! The members index mirrors the `viewer:{room}:members` SET the Valkey
//! scripts maintain, so the fake sweeps the index like production, and
//! the bind holds one lock for check-bind-refresh so concurrent first
//! uses serialize exactly like the Lua step.

use super::MemoryLocalStore;
use super::viewer::{
    ValidateOutcome, ViewerCapability, ViewerError, ViewerStore, hash_viewer_token,
};

#[allow(clippy::unused_async_trait_impl)] // in-memory fake of an async store trait; nothing to await.
impl ViewerStore for MemoryLocalStore {
    async fn viewer_get(
        &self,
        room_id: &str,
        user_id: &str,
    ) -> Result<Option<ViewerCapability>, ViewerError> {
        let inner = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let key = (room_id.to_owned(), user_id.to_owned());
        Ok(inner
            .viewers
            .get(&key)
            .filter(|(_, exp)| *exp > inner.now_secs)
            .and_then(|(json, _)| serde_json::from_str(json).ok()))
    }

    async fn viewer_put(
        &self,
        room_id: &str,
        user_id: &str,
        cap: &ViewerCapability,
        ttl_secs: u64,
    ) -> Result<(), ViewerError> {
        let json =
            serde_json::to_string(cap).map_err(|e| ViewerError::Unavailable(e.to_string()))?;
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let exp = inner.now_secs + ttl_secs;
        inner
            .viewer_members
            .entry(room_id.to_owned())
            .or_default()
            .insert(user_id.to_owned());
        inner
            .viewers
            .insert((room_id.to_owned(), user_id.to_owned()), (json, exp));
        Ok(())
    }

    async fn viewer_touch(
        &self,
        room_id: &str,
        user_id: &str,
        ttl_secs: u64,
    ) -> Result<(), ViewerError> {
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let now = inner.now_secs;
        let key = (room_id.to_owned(), user_id.to_owned());
        if let Some((_, exp)) = inner.viewers.get_mut(&key) {
            *exp = now + ttl_secs;
            *inner.touches.entry(key).or_default() += 1;
        }
        Ok(())
    }

    async fn viewer_delete(&self, room_id: &str, user_id: &str) -> Result<(), ViewerError> {
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        inner
            .viewers
            .remove(&(room_id.to_owned(), user_id.to_owned()));
        if let Some(members) = inner.viewer_members.get_mut(room_id) {
            members.remove(user_id);
            if members.is_empty() {
                inner.viewer_members.remove(room_id);
            }
        }
        Ok(())
    }

    async fn viewer_delete_room(&self, room_id: &str) -> Result<(), ViewerError> {
        // Sweep via the members index, like the Valkey script.
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(members) = inner.viewer_members.remove(room_id) {
            for user_id in members {
                inner.viewers.remove(&(room_id.to_owned(), user_id));
            }
        }
        Ok(())
    }

    async fn viewer_bind(
        &self,
        room_id: &str,
        user_id: &str,
        vt: &str,
        client_ip: &str,
        ttl_secs: u64,
    ) -> Result<ValidateOutcome, ViewerError> {
        // One lock hold for check-bind-refresh, so concurrent first uses
        // serialize: exactly one IP wins, like the Lua step.
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let now = inner.now_secs;
        let key = (room_id.to_owned(), user_id.to_owned());
        let Some((json, exp)) = inner.viewers.get(&key).cloned() else {
            return Ok(ValidateOutcome::Invalid);
        };
        if exp <= now {
            return Ok(ValidateOutcome::Invalid);
        }
        let mut cap: ViewerCapability =
            serde_json::from_str(&json).map_err(|e| ViewerError::Unavailable(e.to_string()))?;
        if cap.token_hash != hash_viewer_token(vt) {
            return Ok(ValidateOutcome::Invalid);
        }
        if cap.bound_ip.is_empty() {
            client_ip.clone_into(&mut cap.bound_ip);
            let json =
                serde_json::to_string(&cap).map_err(|e| ViewerError::Unavailable(e.to_string()))?;
            inner.viewers.insert(key, (json, now + ttl_secs));
            return Ok(ValidateOutcome::Valid);
        }
        if cap.bound_ip != client_ip {
            return Ok(ValidateOutcome::Invalid);
        }
        if let Some((_, exp)) = inner.viewers.get_mut(&key) {
            *exp = now + ttl_secs;
        }
        *inner.touches.entry(key).or_default() += 1;
        Ok(ValidateOutcome::Valid)
    }
}
