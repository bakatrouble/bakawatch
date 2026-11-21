//! HLS endpoint query DTOs (`GET /api/media/local/{id}/hls*`).

use serde::Deserialize;

/// `?vt=&uid=` query (both required; missing answers 403 like a bad token).
/// @openapi
#[derive(Debug, Deserialize)]
pub(crate) struct HlsQuery {
    pub(crate) vt: Option<String>,
    pub(crate) uid: Option<String>,
}
