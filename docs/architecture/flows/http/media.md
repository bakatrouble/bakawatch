# Media routes

`GET`/`HEAD /api/media/proxy/{token}`, `GET`/`HEAD /api/media/local/{id}`,
`GET /api/media/local/{id}/hls`, `GET /api/media/local/{id}/hls/{variantId}`,
`GET /api/thumbnails/{key}`, `POST /api/media/check`, `POST /api/media/local`.

None of these needs a session cookie. Two of them are capability-gated: the proxy token
names one upstream URL (minted earlier by the resolver), and the local-file routes require a
viewer capability `vt` bound to `uid` and to the first client IP that used it.

All media routes live in `crates/media`; the API crate supplies the error rendering
(`crates/api/src/routes/http_problem.rs`), the rate-layer constructors
(`crates/api/src/ratelimit_layers.rs`), and the route wiring.

---

## GET / HEAD /api/media/proxy/{token}

Fetch media bytes through a one-time proxy token.

- **Auth**: possession of the token. The token payload is at `media:proxy:{token}` (7-day
  sliding TTL); when the payload names a `room_id`, the room must still exist
  (`store.live.room_exists`, which reads `room:{id}:state`), so a deleted room rejects its
  tokens with `404`.
- **Rate limit**: per-IP 2400/min and per-token 1200/min (both burst 1200/2400). Layer order
  outermost to innermost: 429 counter for `proxy_ip`, IP governor, 429 counter for
  `proxy_token`, token governor
  (`crates/api/src/routes/proxy.rs:router_with_metrics`,
  `crates/media/src/proxy/routes.rs:router_with`).
- **Request**: path `token`; optional `Range` header.
- **Responses** (GET: problem bodies; HEAD: bare statuses for handler-level failures,
  because `proxy_error_response` sees `head_only`):
  - `200` upstream body or a rewritten/synthetic HLS playlist;
  - `206` upstream byte range (status and `Content-Range` come from upstream);
  - `403 Forbidden upstream` when the stored URL fails the SSRF re-check;
    `403 Forbidden redirect` when a redirect target fails it;
  - `404 Proxy token expired` for an unknown/expired token or a deleted room;
  - `409 upstream_expired` when upstream answers 401/403/404/410 (a stale signed URL);
  - `429 too_many_requests`;
  - `500 store_unavailable` (token read/TTL refresh failed) or `500 proxy_body_invalid`
    (a synthetic playlist body still containing a raw upstream URI);
  - `502 Failed to fetch upstream media` (transport failure, blocked hop budget, or a
    non-2xx that is not a stale status).
- Response headers (`crates/media/src/proxy/headers.rs`): `content-type` (upstream, else
  `application/octet-stream`), `cache-control` `private, no-store` for ranged answers and
  `private, max-age=60, no-transform` otherwise, `accept-ranges` (upstream or `bytes`),
  `access-control-allow-origin: *`, and the upstream `content-length`, `content-range`,
  `etag`, `last-modified` when present. Playlists are served with a short private cache
  (`private, max-age=5, no-transform` for `mpegurl`).

Handler chain:

1. `crates/media/src/proxy/routes.rs:router_with` closure reads `Path(token)`, the method, and
   the `Range` header, then `proxy_handler`.
2. `crates/media/src/proxy/handler.rs:serve_proxy`:
   - `load_payload`: `store.tokens.token_get`; a payload with `room_id` is checked with
     `store.live.room_exists`;
   - `assert_upstream_allowed`: `assert_public_http_url_resolved_with_allowlist` with
     `SystemDns` and the `PROXY_ALLOW_PRIVATE_HOSTS` allow list;
   - `slide_ttls`: `store.tokens.token_refresh` and `store.tokens.by_url_refresh` with
     `MEDIA_PROXY_TTL_SECS`;
   - a `playlist_body` payload (synthetic paired-HLS master) is served directly and never
     fetched; `synthetic_body_has_raw_uri` fails it closed;
   - otherwise `fetch_media` with manual redirects (at most one hop, each hop re-checked
     through the SSRF gate; the transport never follows redirects itself);
   - a stale upstream status on a GET calls
     `StaleRefreshHook::on_stale_upstream(&payload)` and answers `409`; the 409 stands
     while the refresh runs in the background;
   - a likely HLS playlist on a 200 answer without a `Range` goes through
     `HlsRewrite::rewrite_playlist` (`ProxyHls`, `crates/media/src/proxy/hls.rs`), which
     mints a token per child URI (`mint_or_reuse`, inheriting the parent's referer, user
     agent, and room context), replaces a child that fails the SSRF gate with an
     `#EXT-X-PROXY-BLOCKED` comment, and caches the rewritten body in-process (bounded LRU,
     short TTL);
   - everything else is returned with `passthrough_headers`.
3. `proxy_error_response` (`crates/api/src/routes/proxy.rs`) renders `ProxyError`: a bare
   status for `HEAD`, an RFC 9457 problem otherwise.

Store: token read and TTL refresh (Valkey), room-existence read. Background: on `409`, the
stale-refresh task (re-resolve, mint, save, `room:snapshot`); see
[background-jobs.md](background-jobs.md). No other fan-out.

Web: nothing in `web/src/api` calls this; the URL arrives inside item `playableUrl` /
`mediaStreams` / caption `src` values and is consumed by the player
(`web/src/components/player/video/video-source.ts:sourceForLoaded` probes the content type of
a `/api/media/proxy/` source), `<track>` elements, and `<img>` thumbnails.

```mermaid
sequenceDiagram
  autonumber
  participant P as Player
  participant A as proxy handler
  participant DB as Valkey tokens
  participant U as Upstream
  participant H as Hub
  P->>A: GET /api/media/proxy/token
  A->>DB: token_get
  A->>DB: room_exists when payload has room
  A->>A: SSRF re-check URL
  A->>DB: slide token and by-url TTL
  alt synthetic playlist
    A-->>P: 200 rewritten playlist
  else fetch upstream
    A->>U: ranged fetch with manual redirects
    alt stale status 401 403 404 410
      A->>H: on_stale_upstream payload
      A-->>P: 409 upstream_expired
    else success
      A-->>P: 200 or 206 bytes
    end
  end
```

---

## GET / HEAD /api/media/local/{id}

Read a local file as capability-gated byte ranges. The file itself never reaches the server;
the owner's browser serves blocks over the room socket.

- **Auth**: `vt` + `uid` query pair. The capability lives at `viewer:{room}:{user}` (3600 s
  TTL, refreshed on every validated hit) and binds to the first client IP that uses it
  (`MediaCacheRepo::viewer_bind`). A missing pair or a mismatch is `403 invalid_capability`.
- **Rate limit**: per-viewer 1200/min keyed on `uid` (a missing `uid` is `400`), plus the
  per-IP 2400/min governor.
- **Query**: `vt`, `uid`. **Header**: `Range` (one range only; a malformed or multi-range
  header is ignored and the whole object is served).
- **Responses**: `200` full body, `206` one clamped range (at most 256 KiB per read) with
  `Content-Range`, `400` problem (missing `uid`), `403 invalid_capability`, `404 not_found`
  or `not_ready`, `410 owner_offline` (the capability stays valid; the owner's provider is
  away), `416 range_not_satisfiable` with `Content-Range: bytes */<size>`, `429`, `500
  connect_info_missing`/`store_unavailable`, `502 provider_error`, `504 provider_timeout`.
  Success headers: `content-type` from the media meta (else `application/octet-stream`),
  `accept-ranges: bytes`, `cache-control: private, max-age=15`,
  `access-control-allow-origin: *`, `content-length`.
- `HEAD` answers the same status and headers with an empty body; handler-level errors are
  bare statuses (`error(..., head_only)`), and the problem normalizer skips `HEAD`
  altogether. A rate-limit denial is produced by the governor layer before the handler and
  its body is subject to normal `HEAD` response handling.

Handler chain:

1. `crates/api/src/routes/local_range.rs:local_range_handler` reads `Path(id)`,
   `Query<LocalQuery>`, the method, the `Range` header, and the peer IP (`MaybePeer`), resolves the client
   address with `client_address` (trusted-proxy aware), then `serve_local_range`.
2. `crates/media/src/local/serve.rs:serve` → `gate`:
   - both `vt` and `uid` present, else `InvalidCapability`;
   - peer IP present, else `ConnectInfoMissing` (fail closed);
   - `store.media.meta_get(id)`; missing → `NotFound`;
   - `ready` and a non-zero size, else `NotReady`;
   - `validate_viewer_capability` (argon-free SHA-256 token hash compared in Valkey,
     IP bound on first use);
   - `service.providers.is_online(room, media)`; offline → `OwnerOffline`.
3. `planned_span` parses the range (`crates/media/src/local/range.rs`) and clamps a partial
   read to `MAX_SINGLE_READ_BYTES` (256 KiB).
4. `fetch_bytes`: for each 256 KiB block, `store.media.block_get`; a miss calls
   `read_block_from_provider`, which parks a pending read, publishes a room-scoped
   `local-media:read` event carrying `targetUserId` = the media's owner
   (`FanoutEvent::room`, so every member receives it and the owner's client answers), waits
   up to `PROVIDER_TIMEOUT` (10 s), then `store.media.block_put`s the received bytes.
   Timeout → `504`, provider error → `502`, cache failure → `500`.
5. `served_response` builds 200/206 with the headers above.

Store: media meta read, viewer capability read/refresh (Valkey), block cache read/write.
WS: publishes `local-media:read` to the owner; the owner's `local-media:chunk` completes it
(the chunk itself is not a state change and triggers no fan-out). No background work.

Web: `web/src/stores/room-local-source.ts:buildLocalSource` appends
`?vt=…&uid=…` from the `session:capabilities` frame to a stored `/api/media/local/…` path;
`web/src/composables/useLocalSourceRetry.ts` retries on failure. Consumed by the player
(`useVideoSource.ts`, `RoomPlayer.vue`).

```mermaid
sequenceDiagram
  autonumber
  participant P as Player
  participant A as local_range_handler
  participant M as media serve
  participant DB as Valkey media
  participant O as Owner socket
  P->>A: GET /api/media/local/id vt uid Range
  A->>M: serve
  M->>DB: meta_get and viewer_bind
  M->>M: parse and clamp range
  M->>DB: block_get
  alt block cached
    DB-->>M: bytes
  else block missing
    M->>O: local-media:read room target
    O-->>M: local-media:chunk
    M->>DB: block_put
  end
  M-->>P: 200 or 206 bytes
```

---

## GET /api/media/local/{id}/hls

HLS master playlist: one variant per ABR rendition, else one variant wrapping the parent
file.

- **Auth**: same `vt` + `uid` capability gate as the range route.
- **Rate limit**: same per-viewer 1200/min + per-IP 2400/min layers.
- **Responses**: `200 application/vnd.apple.mpegurl` with `cache-control: private,
  max-age=5`, `access-control-allow-origin: *`; refusals map through the range route's
  codes (`403 invalid_capability`, `404 not_found`/`not_ready`, `410 owner_offline`, `429`,
  `500`).
- Chain: `crates/api/src/routes/local_hls.rs:master_handler` →
  `serve.rs:master_playlist` (`gate`, then `master_playlist_text` from
  `crates/media/src/local/hls.rs`; variant URIs keep the `vt`/`uid` query).

## GET /api/media/local/{id}/hls/{variantId}

HLS variant playlist: VOD, fixed 6 s segments expressed as byte ranges of the file.

- **Auth / rate limit**: as above.
- **Responses**: `200 application/vnd.apple.mpegurl`; additionally `404 variant_not_found`
  (the id is not an ABR variant and not the media id) and `404 not_ready` (variant size
  unknown).
- Chain: `variant_handler` → `serve.rs:variant_playlist`: the gate, then locate the variant
  in `meta.abr.variants` (or accept the media id for the single-file case), require a known
  size, then `variant_playlist_text(file_id, size, duration, vt, uid)` with
  `SEGMENT_SECS = 6.0`.
- Both HLS routes are GET-only, so every failure has a problem body.

---

## GET /api/thumbnails/{key}

Serve a server-generated playlist thumbnail.

- **Auth**: none; the key is `sha256(source_url)` lowercase hex.
- **Rate limit**: none.
- **Responses**: `200 image/jpeg` with
  `cache-control: public, max-age=31536000, immutable`. A malformed key (not 64 hex chars)
  or an uncached key answers `404 not_found` (problem body) — the handler never touches a
  path outside the cache directory.
- Chain: `crates/api/src/routes/thumbnails.rs:serve_thumbnail` →
  `ThumbnailCache::shared().read_cached(key)` (`crates/media/src/thumbnail/mod.rs`), which
  validates the key, maps it to `<dir>/<key>.jpg`, and reads the file. The cache directory is
  `THUMBNAIL_CACHE_DIR` or `bakawatch-thumbnails` in the OS temp dir.
- Not in `src/docs/openapi.yaml`; generated by the background thumbnail job and read by
  `<img>` elements in `PlaylistPanel.vue` (`playlistDrag.ts:thumbnailForItem`),
  `MyRoomsDialog.vue` (`currentItem.thumbnailUrl`), and
  `PlaylistImportDialog.vue` (preview entry `thumbnailUrl`).

---

## POST /api/media/check

Probe a URL for playability without touching a room.

- **Auth**: none. **Rate limit**: 10/min per IP (429 counter `media_check`). Mounted only
  when a yt-dlp handle exists.
- **Request**: `{url: string}`; the URL may be a bare host, which is upgraded to `https://`.
  Input longer than `MEDIA_CHECK_URL_MAX_BYTES` (2048) is invalid.
- **Responses**: `200` with either
  `CheckSuccess {playable: true, url, title, playbackMode, durationSeconds, isLive, native,
  streamCount, message}` or
  `CheckFailure {playable: false, url, title, failureReason, message}` where `failureReason`
  is `source_unreachable` (SSRF-blocked or unreachable), `unsupported_format`, or
  `metadata_failed`. Problems: `400 invalid_json` (body is not JSON), `400 invalid_url`
  (missing/non-http(s) URL, unsupported Jellyfin link shape), `429`.
- SSRF denials are a `200 playable: false` answer, never a 500.
- Chain: `crates/api/src/routes/media_check.rs:check_handler` parses the body as
  `MediaCheckBody {url?}`, then `crates/media/src/resolve/check.rs:check`:
  1. length and URL shape checks; a configured Jellyfin link is normalized to its key-free
     item page (`jellyfin::normalize_pasted`);
  2. `resolve_media_source` with the yt-dlp extractor, the CORS probe, `SystemDns`, and the
     private-host allow list;
  3. on success: playback mode, duration, live flag, `native` (YouTube/Vimeo hosts), stream
     count, and a user-facing message;
  4. on failure: the failure code and message.
- Store: none (no persistence, no tokens minted). No WS fan-out.
- Web: `web/src/api/http/media.ts:checkMedia` (generated `checkHandler`) →
  `useCheckMediaMutation` → `web/src/components/playlist/MediaTester.vue` on the landing
  page. `400` is surfaced as `playable: false` with `reason: 'invalid-url'`.

```mermaid
sequenceDiagram
  autonumber
  participant T as MediaTester
  participant A as API media check
  participant R as resolve check
  participant X as yt-dlp and DNS
  T->>A: POST /api/media/check url
  A->>A: parse and normalize URL
  A->>R: check deps url max_bytes
  R->>X: SSRF gate then resolve
  alt playable
    R-->>A: Playable
    A-->>T: 200 CheckSuccess
  else not playable
    R-->>A: Unplayable
    A-->>T: 200 CheckFailure
  end
```

---

## POST /api/media/local

Always `410 Gone` with problem code `upload-disabled` ("Uploads are disabled; the provider
browser holds the file"). Anonymous, no rate limit, no store access. Chain:
`crates/api/src/routes/local.rs:local_upload_disabled`. Nothing in the web app calls it;
`LocalFilePicker.vue` reads the file locally and the flow continues through
`POST /api/rooms/{id}/playlist/items/local` plus the socket's `local-media:ready`.
