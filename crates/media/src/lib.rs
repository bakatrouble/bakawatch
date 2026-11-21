//! Remote/local media pipeline: resolve, proxy, thumbnails, duration,
//! local-file relay, and the yt-dlp wrapper.
//!
//! Split out of the `bakasync` monolith (SYNC-206 step 5): everything here
//! depends on [`bakasync_domain`] and [`bakasync_store`] only, never on the
//! monolith. The monolith (`bakasync`) re-exports these items from their
//! original `bakasync::media::*` paths, so callers and tests keep working.
//!
//! Seams where the media pipeline touches monolith-owned layers (the crate
//! must not depend on the API, config/CLI, rate-limit, or telemetry layers):
//!
//! * [`proxy::routes`]: the route takes its rate-limit layers as an injected
//!   closure and its error rendering as a mapping function. The monolith
//!   passes the PLAN §2.7 governors + 429 counters plus the
//!   `http_problem::problem_response` mapping; tests pass the identity
//!   closure and the same mapping.
//! * [`ytdlp::YtDlpConfig`]: the small config struct the monolith fills from
//!   `ServeConfig` (binary paths, proxy settings, timeouts, Valkey URL).
//!   The egress clients ([`upstream`]) take no config at all (reqwest reads
//!   the proxy environment itself, in both cases).
//! * `proxy::handler` reports failures as [`proxy::ProxyError`], which the
//!   monolith maps to an RFC 9457 problem response (`GET`) or a bare status
//!   (`HEAD`); the media crate never imports the API layer.
//! * Telemetry redaction is the shared [`bakasync_domain::redact`] copy (moved
//!   to the domain crate in this step) for span fields.
//! * [`local::relay`] / [`local::hls`]: the S2C `local-media:read` /
//!   `local-media:ready` JSON is built directly (shapes pinned by unit
//!   tests), and the C2S parse functions take plain media-owned view structs
//!   ([`local::relay::ChunkMessage`], [`local::hls::AbrPublishFields`])
//!   the monolith WS transport adapts its schema structs into.
//!   [`local::relay::SocketId`] mirrors the monolith `SocketId` (`u64`).
//!
//! I/O lives here: Valkey commands, reqwest fetches, yt-dlp extracts, and
//! ffprobe/ffmpeg runs. Pure policy (ladder selection, token mint logic,
//! safety predicates) already lives in [`bakasync_domain`]; the Valkey
//! backends live in [`bakasync_store`].
//!
//! The ffmpeg and yt-dlp integration tests stay ignored-by-default, as
//! before: `real_binary_extracts_metadata` (needs `YTDLP_BIN`), and the
//! live-Valkey round-trips (need `VALKEY_URL` / `VALKEY_TEST_URL`).

// See the crate `Cargo.toml [lints]`: test code may unwrap/expect freely,
// while production builds warn on panicking helpers.
#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::dbg_macro,
        clippy::todo,
        clippy::unimplemented
    )
)]

pub mod duration;
pub mod local;
pub mod proxy;
pub mod resolve;
pub mod thumbnail;
pub mod upstream;
pub mod url_safety;
pub mod ytdlp;
