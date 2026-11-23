//! Local-range endpoint query DTOs (`GET/HEAD /api/media/local/{id}`).

use serde::Deserialize;

/// `?vt=&uid=` query (both required; missing answers 403 like a bad token).
/// @openapi
#[derive(Debug, Deserialize)]
pub struct LocalQuery {
    pub vt: Option<String>,
    pub uid: Option<String>,
}
