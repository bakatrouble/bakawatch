//! Storage seam for the playlist REST handlers.
//!
//! [`PlaylistStore`] extends the auth read surface
//! ([`PlaylistAuthStore`](super::playlist_access::PlaylistAuthStore)) with the
//! writes one mutation needs: persisting the room record, loading a stored
//! preview, and running the media resolver for add/retry follow-ups.
//! Implemented for the production [`Store`](crate::storage::valkey::Store);
//! tests use the in-process fake in `tests/support`.

use super::playlist_access::PlaylistAuthStore;
use crate::config::ServeConfig;
use bakasync_media::resolve::ResolvedMedia;
use bakasync_ws::realtime::delete_store::DeleteStore;
use bakasync_ws::realtime::state::RoomState;

/// Storage seam for `POST/PATCH/DELETE /api/rooms/{id}/playlist/...`.
pub trait PlaylistStore: PlaylistAuthStore {
    /// Persist the mutated room record.
    fn save_state(&self, state: &RoomState)
    -> impl Future<Output = Result<(), Self::Error>> + Send;
    /// Load a stored preview record by id (`None` when expired or unknown).
    fn load_preview(
        &self,
        preview_id: &str,
    ) -> impl Future<
        Output = Result<
            Option<bakasync_ws::realtime::playlist_preview::PreviewRecord>,
            Self::Error,
        >,
    > + Send;
    /// Run the media resolver for `url` (add/retry follow-up): `Some(Ok(_))`
    /// when the item resolved, `Some(Err(_))` with the failure message when
    /// the resolve failed, `None` when this backend never resolves (the
    /// in-process test fake leaves the item `resolving`, exactly like the WS
    /// Fake backend does).
    fn resolve_media(
        &self,
        serve: &ServeConfig,
        url: &str,
        name: Option<&str>,
    ) -> impl Future<Output = Option<Result<ResolvedMedia, String>>> + Send;
}

impl PlaylistAuthStore for bakasync_store::valkey::Store {
    type Error = bakasync_store::valkey::StoreError;

    async fn load_state(&self, room_id: &str) -> Result<Option<RoomState>, Self::Error> {
        DeleteStore::load_state(self, room_id).await
    }

    async fn identity_matches(
        &self,
        room_id: &str,
        user_id: &str,
        secret: &str,
    ) -> Result<bool, Self::Error> {
        DeleteStore::identity_matches(self, room_id, user_id, secret).await
    }
}

impl PlaylistStore for bakasync_store::valkey::Store {
    async fn save_state(&self, state: &RoomState) -> Result<(), Self::Error> {
        self.put_room_state(state).await.map_err(|err| match err {
            bakasync_ws::realtime::store::RoomStoreError::Store(err) => err,
            bakasync_ws::realtime::store::RoomStoreError::Json(_) => {
                bakasync_store::valkey::StoreError::from(redis::RedisError::from((
                    redis::ErrorKind::Client,
                    "corrupt room state",
                )))
            }
        })
    }

    async fn load_preview(
        &self,
        preview_id: &str,
    ) -> Result<Option<bakasync_ws::realtime::playlist_preview::PreviewRecord>, Self::Error> {
        use bakasync_ws::realtime::playlist_preview::PreviewStore as _;
        let raw = self
            .get_preview(&bakasync_store::valkey::keys::playlist_preview(preview_id))
            .await
            .map_err(|_| {
                bakasync_store::valkey::StoreError::from(redis::RedisError::from((
                    redis::ErrorKind::Client,
                    "preview store failure",
                )))
            })?;
        raw.map(|json| {
            serde_json::from_str(&json).map_err(|_| {
                bakasync_store::valkey::StoreError::from(redis::RedisError::from((
                    redis::ErrorKind::Client,
                    "corrupt preview record",
                )))
            })
        })
        .transpose()
    }

    async fn resolve_media(
        &self,
        serve: &ServeConfig,
        url: &str,
        name: Option<&str>,
    ) -> Option<Result<ResolvedMedia, String>> {
        let engine = crate::ws_config::ws_config_from_serve(serve);
        let allow = bakasync_ws::realtime::playlist_live::allowlist(&engine);
        Some(
            bakasync_ws::realtime::playlist_live::run_resolver(&engine, &allow, url, name)
                .await
                .map_err(|err| err.to_string()),
        )
    }
}
