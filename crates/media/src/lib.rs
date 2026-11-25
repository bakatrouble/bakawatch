//! Remote/local media pipeline: resolve, proxy, thumbnails, duration,
//! local-file relay, and the yt-dlp wrapper.
//!
//! Split out of the single-crate layout: everything here
//! depends on [`bakawatch_store`], [`bakawatch_telemetry`], and
//! [`bakawatch_schema`] only, never on the API, WS, or binary crates.
//!
//! Seams where the media pipeline touches API/WS/binary-owned layers (the crate
//! must not depend on the API, config/CLI, rate-limit, or telemetry layers):
//!
//! * [`proxy::routes`]: the route takes its rate-limit layers as an injected
//!   closure and its error rendering as a mapping function. The API crate
//!   passes the governors + 429 counters plus the
//!   `http_problem::problem_response` mapping; tests pass the identity
//!   closure and the same mapping.
//! * [`ytdlp::YtDlpConfig`]: the small config struct the API crate fills from
//!   [`config::MediaArgs`] (binary paths, the in-process egress address,
//!   timeouts) plus the Valkey URL from the store args.
//!   The egress clients ([`upstream`]) take no config: the binary records the
//!   egress address once ([`bakawatch_egress::endpoint`]) and the builders
//!   install it as an explicit proxy, with ambient proxy variables disabled.
//! * `proxy::handler` reports failures as [`proxy::ProxyError`], which the
//!   API crate maps to an RFC 9457 problem response (`GET`) or a bare status
//!   (`HEAD`); the media crate never imports the API layer.
//! * Telemetry redaction is the shared [`bakawatch_telemetry::redact`] copy
//!   for span fields.
//! * [`local::relay`] / [`local::hls`]: the S2C `local-media:read` /
//!   `local-media:ready` JSON is built directly (shapes pinned by unit
//!   tests), and the C2S parse functions take plain media-owned view structs
//!   ([`local::relay::ChunkMessage`], [`local::hls::AbrPublishFields`])
//!   the WS transport adapts its schema structs into.
//!   [`local::relay::SocketId`] mirrors the WS `SocketId` (`u64`).
//!
//! I/O lives here: Valkey commands, reqwest fetches, yt-dlp extracts, and
//! ffprobe/ffmpeg runs. Pure policy (ladder selection, token mint logic,
//! safety predicates) lives beside the I/O here; the Valkey backends live
//! in [`bakawatch_store`].
//!
//! The ffmpeg and yt-dlp integration tests are ignored-by-default:
//! `real_binary_extracts_metadata` (needs `YTDLP_BIN`), and the
//! live-Valkey round-trips (need `VALKEY_URL` / `VALKEY_TEST_URL`).

pub mod config;
pub mod duration;
pub mod ffprobe;
pub mod local;
pub mod model;
pub mod proxy;
pub mod resolve;
pub mod sponsorblock;
pub mod thumbnail;
pub mod upstream;
pub mod ytdlp;
