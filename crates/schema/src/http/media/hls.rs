//! HLS endpoint query DTOs (`GET /api/media/local/{id}/hls*`).

use serde::Deserialize;

/// `?vt=&uid=` query (both required; missing answers 403 like a bad token).
/// @openapi
#[derive(Debug, Deserialize)]
pub struct HlsQuery {
    pub vt: Option<String>,
    pub uid: Option<String>,
}
