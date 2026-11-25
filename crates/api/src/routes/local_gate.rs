//! Shared auth pieces for the capability-gated local-file routes (L01/L03,
//! The peer-address extractor and the per-viewer rate-limit key.
//!
//! Split from [`super::local_range`] to keep both range files under the
//! 400-line cap. Both the range route and the HLS routes gate on the same
//! `vt`/`uid` viewer capability and key their per-viewer limit the same way.
//! (Named `local_gate`, not `local_auth`: it has nothing to do with the
//! password-login `local_auth_enabled` setting.)

use std::net::{IpAddr, SocketAddr};

use axum::extract::{ConnectInfo, FromRequestParts};
use axum::http::StatusCode;
use tower_governor::{GovernorError, key_extractor::KeyExtractor};

/// Peer address for the local-file routes: `None` fails closed with 500.
/// Newtype because axum 0.8's `Option<T>` extractor needs
/// `OptionalFromRequestParts`.
pub struct MaybePeer(pub Option<IpAddr>);

#[allow(
    clippy::unused_async_trait_impl,
    reason = "axum extractor trait requires async; this one only reads extensions."
)]
impl<St> FromRequestParts<St> for MaybePeer
where
    St: Send + Sync,
{
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        _state: &St,
    ) -> Result<Self, Self::Rejection> {
        Ok(Self(
            parts
                .extensions
                .get::<ConnectInfo<SocketAddr>>()
                .map(|info| info.0.ip()),
        ))
    }
}

/// Keys the per-viewer limit on the `uid` query value (missing denies 400).
#[derive(Clone, Debug, Default)]
pub struct LocalViewerExtractor;

impl KeyExtractor for LocalViewerExtractor {
    type Key = String;

    fn extract<T>(&self, req: &http::Request<T>) -> Result<String, GovernorError> {
        req.uri()
            .query()
            .unwrap_or_default()
            .split('&')
            .filter_map(|pair| pair.split_once('='))
            .find(|(name, _)| *name == "uid")
            .map(|(_, value)| value.trim().to_owned())
            .filter(|value| !value.is_empty())
            .ok_or_else(|| GovernorError::Other {
                code: StatusCode::BAD_REQUEST,
                msg: None,
                headers: None,
            })
    }
}
