//! Web frontend bundle: embedded `web/dist` in release, Vite dev proxy in
//! debug. Merge the router LAST so every API route keeps priority; unknown
//! `/api/*` paths stay 404 in both modes.

/// The web bundle source. With the `embed` feature this embeds `web/dist`
/// (built by the `web-build` stage) into the binary; each compressible asset
/// carries a `<path>.gz` sibling, written by the root `build.rs` before the
/// macro reads the folder. With the `dir` feature it is a marker: the files
/// are read from `SPA_DIST_DIR` at runtime and nothing is embedded.
#[cfg(feature = "embed")]
#[derive(Clone, Copy, rust_embed::Embed)]
#[folder = "web/dist/"]
pub struct WebDist;

#[cfg(feature = "dir")]
#[derive(Clone, Copy)]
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
