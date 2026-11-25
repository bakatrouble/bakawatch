# `bakawatch-media` architecture

`crates/media` is the media pipeline of the workspace: resolving a pasted URL
into playable streams, proxying upstream bytes, HLS playlist rewriting,
thumbnails, duration probes, the local-file relay, SponsorBlock, and the
yt-dlp wrapper.

Crate package name `bakawatch-media`, edition 2024. It depends on
`bakawatch-schema`, `bakawatch-store`, `bakawatch-egress`,
`bakawatch-telemetry`, plus `axum`, `base64`, `easy-ffprobe`, `m3u8-rs`,
`rand`, `reqwest`, `serde`, `serde_json`, `sha2`, `thiserror`, `tokio`,
`tracing`, `url`, `yt-dlp`, `rust_iso639`.

`crates/media/src/lib.rs` states the crate must not depend on the API,
config/CLI, rate-limit or telemetry layers, and names the seams that keep those
layers out:

| Seam | Where | Who supplies the other half |
| --- | --- | --- |
| Rate limits on the proxy route | `proxy::routes::router_with` takes `apply_rate_limits` | API crate (per-IP 240/min, per-token 120/min) |
| Error rendering | handler returns `proxy::ProxyError`; `map_error` is injected | API crate (`problem_response`, RFC 9457) |
| yt-dlp settings | `config::MediaArgs::ytdlp_config` fills `ytdlp::YtDlpConfig` | binary |
| Egress endpoint | `bakawatch_egress::endpoint` records the address once | binary, before any client is built |
| Local-media WS messages | S2C JSON built directly; C2S parsed from media-owned view structs | WS transport adapts its schema structs |
| Telemetry redaction | `bakawatch_telemetry::redact::redact` | shared crate |

No `unsafe`. Workspace lint policy applies (`[lints] workspace = true`).

## Module tree

```
crates/media/src/
├── lib.rs
├── config.rs                  MediaArgs, JellyfinServer, JellyfinApiKey
├── model.rs                   ResolvedMedia and companion wire types
├── duration.rs                sane-duration policy over ffprobe
├── ffprobe.rs                 every ffprobe read
├── sponsorblock.rs            SponsorBlock skipSegments fetch
├── upstream.rs                media egress reqwest clients
├── local/                     local-file relay (L01/L03)
│   ├── mod.rs
│   ├── blocks.rs              256 KiB block math
│   ├── range.rs               Range header parsing
│   ├── viewer.rs              viewer capability tokens
│   ├── relay.rs               provider channel, pending chunks
│   ├── serve.rs               gate + block assembly
│   └── hls.rs                 ABR publish + HLS playlists
├── proxy/                     media proxy (T20/T21)
│   ├── mod.rs
│   ├── handler.rs             GET/HEAD /api/media/proxy/{token}
│   ├── routes.rs              axum route + injected layers
│   ├── transport.rs           manual-redirect upstream fetch
│   ├── headers.rs             allowlisted response headers
│   ├── hooks.rs               HlsRewrite / StaleRefreshHook seams
│   ├── hls.rs                 proxy HLS rewrite
│   ├── hls_cache.rs           bounded LRU of rewritten bodies
│   └── mint.rs                SSRF-gated token mint
├── resolve/                   remote resolve pipeline (T19)
│   ├── mod.rs                 resolve_media_source
│   ├── classify.rs            URL classification helpers
│   ├── stream_plan.rs         direct vs relay
│   ├── cors_probe.rs          CORS probe + verdict cache
│   ├── direct_link.rs         generic-extractor fallback check
│   ├── enrich.rs              background caption enrichment (N03)
│   ├── check.rs               "is this URL playable" report
│   ├── ladder.rs              selectable ladder + yt-dlp args
│   ├── paired_hls.rs          split-AV HLS pairing
│   ├── audio_lang.rs          original-audio preference
│   ├── audio_tracks.rs        audioTracks[] builder
│   ├── captions.rs            textTracks[] builder
│   ├── track_order.rs         shared track ordering
│   ├── chapters.rs            chapter spans
│   └── jellyfin/              Jellyfin links (SYNC-245..247)
│       ├── mod.rs             link classification
│       ├── client.rs          item fetch + master URL
│       ├── tracks.rs          audio/subtitle tracks
│       ├── collection.rs      series/season episode listing
│       └── language.rs        ISO 639 → BCP-47
├── thumbnail/                 server-side thumbnails
│   ├── mod.rs
│   └── keys.rs                cache key helpers
└── ytdlp/                     yt-dlp wrapper (T16)
    ├── mod.rs
    ├── runner.rs              YtDlp, YtDlpConfig, VideoInfo
    ├── format_info.rs         FormatInfo
    ├── error.rs               YtDlpError
    ├── gate.rs                semaphore + timeout
    ├── heartbeat.rs           lock/lease TTL renewal
    ├── lock.rs                single-flight extract lock
    ├── neg_cache.rs           60 s negative cache
    ├── lease.rs               resolve lease
    ├── reclaim.rs             abandoned-lease reclaim pass
    └── metrics.rs             event-hook counters
```

## Crate dependencies

```mermaid
graph LR
  media["bakawatch-media"]
  schema["bakawatch-schema"]
  store["bakawatch-store"]
  egress["bakawatch-egress"]
  telemetry["bakawatch-telemetry"]
  yt["yt-dlp crate"]
  ff["easy-ffprobe"]
  m3u8["m3u8-rs"]
  media --> schema
  media --> store
  media --> egress
  media --> telemetry
  media --> yt
  media --> ff
  media --> m3u8
```

`egress` is a dependency of `media`, never the reverse: `media` uses
`bakawatch_egress::guard` for every URL check, `endpoint` for the proxy URL,
and `config` types when building `MediaArgs::egress_config`.

## Internal dependency graph (edges are `use`/call relations)

```mermaid
graph TD
  lib["lib.rs"]
  config["config.rs"]
  model["model.rs"]
  upstream["upstream.rs"]
  ress["resolve/mod.rs"]
  classify["resolve/classify"]
  plan["resolve/stream_plan"]
  probe["resolve/cors_probe"]
  direct["resolve/direct_link"]
  ladder["resolve/ladder"]
  paired["resolve/paired_hls"]
  audio["resolve/audio_tracks"]
  captions["resolve/captions"]
  order["resolve/track_order"]
  chapters["resolve/chapters"]
  enrich["resolve/enrich"]
  check["resolve/check"]
  jf["resolve/jellyfin"]
  ph["proxy/handler"]
  routes["proxy/routes"]
  phls["proxy/hls"]
  hcache["proxy/hls_cache"]
  mint["proxy/mint"]
  hooks["proxy/hooks"]
  pheaders["proxy/headers"]
  ptrans["proxy/transport"]
  serve["local/serve"]
  lrelay["local/relay"]
  lhls["local/hls"]
  lrange["local/range"]
  viewer["local/viewer"]
  thumb["thumbnail"]
  dur["duration.rs"]
  ffp["ffprobe.rs"]
  sb["sponsorblock.rs"]
  yt["ytdlp"]
  lib --> config
  lib --> ress
  lib --> ph
  lib --> serve
  lib --> thumb
  lib --> yt
  config --> yt
  ress --> classify
  ress --> plan
  ress --> probe
  ress --> direct
  ress --> ladder
  ress --> paired
  ress --> captions
  ress --> audio
  ress --> chapters
  ress --> jf
  check --> ress
  check --> jf
  enrich --> captions
  enrich --> ladder
  paired --> audio
  audio --> order
  captions --> order
  ph --> pheaders
  ph --> hooks
  ph --> ptrans
  routes --> ph
  phls --> hcache
  phls --> mint
  mint --> hooks
  ptrans --> pheaders
  ptrans --> upstream
  serve --> lrelay
  serve --> lrange
  serve --> viewer
  serve --> lhls
  thumb --> ffp
  dur --> ffp
  sb --> upstream
  sb --> model
  yt --> ytdlp
```

## Documents

| File | Contents |
| --- | --- |
| [01-crate-root-model-config.md](01-crate-root-model-config.md) | `lib.rs` module inventory, `model.rs` wire types and helpers, `config.rs` (`MediaArgs`, Jellyfin settings) |
| [02-resolve-pipeline.md](02-resolve-pipeline.md) | `resolve/mod.rs`, classification, stream plan, CORS probe, direct-link check, caption enrichment, playability check; resolve flowchart |
| [03-resolve-ladder-and-tracks.md](03-resolve-ladder-and-tracks.md) | Ladder selection, split-AV pairing, audio/caption track builders, ordering, chapters |
| [04-resolve-jellyfin.md](04-resolve-jellyfin.md) | Jellyfin link shapes, item fetch, master URL, tracks, collections, language mapping |
| [05-proxy-core.md](05-proxy-core.md) | Egress HTTP clients (`upstream.rs`), proxy handler, route, hooks, headers, upstream transport |
| [06-proxy-hls-and-mint.md](06-proxy-hls-and-mint.md) | Token mint, paired-master rewriting, HLS rewrite, rewrite cache; HLS rewrite flowchart |
| [07-ytdlp.md](07-ytdlp.md) | yt-dlp wrapper, config, gate, lock, negative cache, lease, reclaim, metrics |
| [08-local-relay.md](08-local-relay.md) | Local-file range route, viewer capability, provider channel, block cache, ABR/HLS |
| [09-thumbnails-duration-ffprobe.md](09-thumbnails-duration-ffprobe.md) | Thumbnail cache and generation, ffprobe reads, duration policy, SponsorBlock |

Related existing docs (read-only): [crate-dependencies](../../../crate-dependencies.md),
[configuration](../../../configuration.md), [data-model](../../../data-model.md),
[telemetry](../../../telemetry.md).

## Pipeline at a glance

1. Resolve: `resolve::resolve_media_source` → SSRF gate → Jellyfin branch →
   `.ts` reject → Jellyfin/Emby shaping → native fast path → yt-dlp extract →
   generic direct-link content check → ladder → paired HLS → CORS/relay plan.
2. Mint: every upstream URL in the resolved item gets a proxy token
   (`proxy::mint`) before it is stored or returned (the mint step runs outside
   this crate).
3. Serve: `proxy::serve_proxy` loads the token, re-checks SSRF, slides TTLs,
   serves synthetic bodies directly, or fetches upstream with at most one
   manually re-checked redirect. HLS bodies are rewritten to child tokens.
4. Local files: the provider browser holds the bytes; viewers read 256 KiB
   blocks through `local::serve`, which parks provider reads in
   `local::relay` and caches blocks in Valkey.
5. Background work: caption enrichment, reclaim pass, heartbeat loops, HLS
   rewrite cache expiry (lazy), thumbnail generation single-flight.

## Workers seen

Background tasks spawned by this crate (file → function):

- `crates/media/src/resolve/enrich.rs` → `spawn_caption_enrichment`
  (`tokio::spawn` of one enrichment extract per call).
- `crates/media/src/ytdlp/heartbeat.rs` → `HeartbeatGuard::start`
  (interval task renewing a lock/lease key until dropped).
- `crates/media/src/ytdlp/reclaim.rs` → `spawn_reclaim_task`
  (interval loop running `reclaim_abandoned_resolves`).
- `crates/media/src/ytdlp/reclaim.rs` → `spawn_reclaim_task_with_shutdown`
  (same loop, stops on a `watch` shutdown signal).
- `crates/media/src/thumbnail/mod.rs` → `generate_thumbnail` /
  `ffmpeg_to_jpeg` (spawns `ffmpeg` child processes, not tokio tasks; timed
  with `tokio::time::timeout`; `child.start_kill()` on timeout).

`proxy/hls_cache.rs` deliberately runs no task: expiry is lazy on read.
