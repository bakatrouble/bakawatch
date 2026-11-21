//! Local-range endpoint query DTOs (`GET/HEAD /api/media/local/{id}`).

use serde::Deserialize;

/// `?vt=&uid=` query (both required; missing answers 403 like a bad token).
/// @openapi
#[derive(Debug, Deserialize)]
pub(crate) struct LocalQuery {
    pub(crate) vt: Option<String>,
    pub(crate) uid: Option<String>,
}
