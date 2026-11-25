//! Web frontend bundle: embedded `web/dist` in release, Vite dev proxy in
//! debug. Merge the router LAST so every API route keeps priority; unknown
//! `/api/*` paths stay 404 in both modes.

/// Embedded production bundle (`web/dist`, built by the `web-build` stage).
/// Each compressible asset also carries a `<path>.gz` sibling, written by
/// the root `build.rs` before this macro reads the folder; `spa_router`
/// serves it instead of the plain file to a client whose `Accept-Encoding`
/// lists `gzip`.
#[derive(Clone, Copy, rust_embed::Embed)]
#[folder = "web/dist/"]
pub struct WebDist;

/// SPA router: release serves the embedded bundle (`index.html` fallback
/// with 200); debug reverse-proxies the Vite dev server (`WEB_DEV_URL`,
/// default `http://127.0.0.1:5173`, trailing `/` trimmed).
pub fn spa_router<S>() -> axum::Router<S>
where
    S: Clone + Send + Sync + 'static,
{
    axum_vite_spa_bundle::spa_router(axum_vite_spa_bundle::SpaConfig::new(
        WebDist,
        "WEB_DEV_URL",
        "http://127.0.0.1:5173",
        ["/api/"],
    ))
}
