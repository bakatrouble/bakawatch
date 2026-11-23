//! Media schemas.

use serde::{Deserialize, Serialize};

// ABR rendition wire type, shared by the local-media messages and media.

/// Numeric schema bounds: bandwidth (bit/s), sizeBytes, height (px).
pub const MAX_BANDWIDTH_BPS: u64 = 200_000_000;
pub const MAX_VARIANT_BYTES: u64 = 1 << 43;

/// One ABR rendition, as published by the provider browser.
/// @openapi
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AbrVariant {
    /// Rendition file's own `media:local:{id}`.
    pub local_media_id: String,
    /// Height in px (width estimated 16:9, see module docs).
    pub height: u32,
    /// Bits per second (1..=[`MAX_BANDWIDTH_BPS`]).
    pub bandwidth: u64,
    /// Display label (≤64 chars).
    #[serde(default)]
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mime_type: Option<String>,
    /// Rendition size in bytes (1..=[`MAX_VARIANT_BYTES`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_bytes: Option<u64>,
    /// Display name.
    #[serde(default)]
    pub name: String,
}
