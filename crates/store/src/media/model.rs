//! Media record and error types. The repo that stores them is
//! [`MediaCache`](crate::store::MediaCache); the media crate builds its
//! policy on these.

use bakasync_schema::shared::abr::AbrVariant;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::valkey::StoreError;

/// ABR record stored on the parent meta (`abr` field): `status` is always
/// `"ready"`; `duration_sec` drives the 6 s segmentation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AbrInfo {
    pub status: String,
    pub duration_sec: f64,
    pub variants: Vec<AbrVariant>,
}

/// Local media meta (`media:local:{id}`, no TTL, removed with its room).
/// Mirrors the `local_file` playlist item fields the range route needs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalMediaMeta {
    /// Media id (the `{id}` in the range route).
    pub id: String,
    /// Owning room.
    pub room_id: String,
    /// Provider identity (the playlist item owner).
    pub owner_user_id: String,
    /// Display name from `local-media:ready`.
    #[serde(default)]
    pub name: String,
    /// Total bytes, declared by the provider. The range route requires it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_bytes: Option<u64>,
    /// MIME type from `local-media:ready`, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_type: Option<String>,
    /// Provider marked the item ready via `local-media:ready`.
    #[serde(default)]
    pub ready: bool,
    /// ABR record from `local-media:abr:publish`, if the provider published
    /// renditions (L03; absent until the first publish).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub abr: Option<AbrInfo>,
}

/// Stored capability: the token hash plus the viewer identity and bound IP.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewerCapability {
    /// Lowercase hex SHA-256 of the `vt` token (the token itself is never
    /// stored, like the anonymous identity hash).
    pub token_hash: String,
    /// Viewer identity from `uid=`.
    pub user_id: String,
    /// Room from the viewer key.
    pub room_id: String,
    /// IP that first used the token; empty until first use.
    #[serde(default)]
    pub bound_ip: String,
}

/// Backend errors for [`MediaMetaStore`](crate::media::seams::MediaMetaStore).
#[derive(Debug, thiserror::Error)]
pub enum MetaError {
    /// The store is unreachable or misbehaving.
    #[error("local media store unavailable: {0}")]
    Unavailable(String),
}

impl From<StoreError> for MetaError {
    fn from(err: StoreError) -> Self {
        Self::Unavailable(err.to_string())
    }
}

/// Backend errors for [`ViewerStore`](crate::media::seams::ViewerStore).
#[derive(Debug, thiserror::Error)]
pub enum ViewerError {
    /// The store is unreachable or misbehaving.
    #[error("viewer store unavailable: {0}")]
    Unavailable(String),
}

impl From<StoreError> for ViewerError {
    fn from(err: StoreError) -> Self {
        Self::Unavailable(err.to_string())
    }
}

/// Backend errors for [`BlockCache`](crate::media::seams::BlockCache).
#[derive(Debug, thiserror::Error)]
pub enum BlockError {
    /// The store is unreachable or misbehaving.
    #[error("block cache unavailable: {0}")]
    Unavailable(String),
}

impl From<StoreError> for BlockError {
    fn from(err: StoreError) -> Self {
        Self::Unavailable(err.to_string())
    }
}

/// Room-check failures (store unreachable: fail closed with 500).
#[derive(Debug, Error)]
pub enum RoomCheckError {
    /// The store could not answer.
    #[error("room check unavailable: {0}")]
    Store(String),
}

impl From<StoreError> for RoomCheckError {
    fn from(err: StoreError) -> Self {
        Self::Store(err.to_string())
    }
}
