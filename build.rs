//! Build-time API documents (oas-forge, PLAN §3): `cargo build` regenerates
//! the committed exports from the doc annotations, so the served specs and
//! the web generators never go stale.
//!
//! The HTTP document (scoped `http`) goes to `docs/openapi/openapi.yaml`,
//! and the WebSocket document (the `@asyncapi`/`@channel` blocks) goes to
//! `docs/asyncapi/asyncapi.yaml`. Both carry the crate version through the
//! `{{CARGO_PKG_VERSION}}` placeholder in their root blocks, so
//! `Cargo.toml` is the only place the version is written.
//! `emit_cargo_directives(true)`, as the oas-forge docs suggest, rebuilds
//! when a source changes and surfaces findings as Cargo warnings.

use std::path::PathBuf;

use oas_forge::{Generator, OutputKind};

fn main() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));

    if let Err(error) = Generator::new()
        .input(root.join("src"))
        .scope("http")
        .output_as(OutputKind::Full, root.join("docs/openapi/openapi.yaml"))
        .emit_cargo_directives(true)
        .generate()
    {
        eprintln!("OpenAPI generation failed: {error:?}");
        std::process::exit(1);
    }

    if let Err(error) = Generator::new()
        .input(root.join("src"))
        .output_as(
            OutputKind::AsyncApi,
            root.join("docs/asyncapi/asyncapi.yaml"),
        )
        .emit_cargo_directives(true)
        .generate()
    {
        eprintln!("AsyncAPI generation failed: {error:?}");
        std::process::exit(1);
    }
}
