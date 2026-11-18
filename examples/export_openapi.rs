//! Export the utoipa OpenAPI document (PLAN §3, `utoipa 6.0.0`).
//!
//! Run: `cargo run --example export_openapi`
//! Writes `docs/openapi/openapi.json`. The document comes from
//! [`bakasync::openapi::ApiDoc`] (served at `GET /api.json`); this example
//! only serializes it to a committed file for the web generator.

use bakasync::openapi::ApiDoc;
use utoipa::OpenApi;

fn main() {
    let mut spec = ApiDoc::openapi();
    spec.info.version = env!("CARGO_PKG_VERSION").to_owned();
    let json = serde_json::to_string_pretty(&spec).expect("spec to JSON");
    let path =
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("docs/openapi/openapi.json");
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("create docs/openapi");
    }
    std::fs::write(&path, json + "\n").expect("write spec");
    println!(
        "wrote {} ({} paths)",
        path.display(),
        spec.paths.paths.len()
    );
}
