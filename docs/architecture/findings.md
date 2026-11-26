# Findings recorded while documenting

These are places where the code disagrees with its comments or with the published API documents, or where the code looks unfinished. The documentation agents reported each one from the code they read. None has been fixed yet. Each possible defect was then checked against the code end to end; the Verdict column gives the result and its Kaneo task. No test has reproduced any of them yet. Each entry names the page that has the detail.

## Possible defects

| # | Finding | Detail | Verdict |
| --- | --- | --- | --- |
| 1 | `playlist::rest::mutation::mutate` writes with an unfenced `put_state`, while the WS paths use the CAS loop. A REST playlist write can overwrite a concurrent WS write. | [rust/realtime/playlist-rest.md](rust/realtime/playlist-rest.md) | Confirmed, high: SYNC-285. **Fixed on `fix/state-cas`.** Every room write (REST playlist, first-play, reclaim, stale refresh, settings and its rename rollback, kick, role) now runs `room_state_update`; the resolve mint runs before the write. Regression tests: `resolve::reclaim::concurrent_write_during_resolve_survives_the_save` and `first_play_concurrent_write_during_resolve_survives`. |
| 2 | The join-password argon2 verify runs synchronously inside the CAS closure, not on the blocking pool that `identity::argon` requires. `verify_join_password_async` and `set_join_password` have no callers. | [rust/realtime/identity.md](rust/realtime/identity.md) | Confirmed, medium: SYNC-286. Fixed on `fix/join`: the verify runs on the blocking pool before the CAS, and the commit refuses a verdict whose stored hash changed. |
| 3 | The live resolve lease (`first_play.rs`) has no heartbeat. A resolve that runs longer than the 10 to 30 second TTL loses its lease, and the reclaim pass can run it a second time. | [workers/03-resolve-workers.md](workers/03-resolve-workers.md) | Confirmed, medium: SYNC-287. Fixed on `fix/workers`: the lease is renewed by a heartbeat for the whole resolve. |
| 4 | When a per-room ticker panics, its `claim_ticker` entry stays set, so later joins never restart that room's ticker. | [workers/02-room-runtime.md](workers/02-room-runtime.md) | Confirmed, medium: SYNC-288. A join/exit race causes the same failure without a panic. Fixed on `fix/workers`: the claim is a drop guard and the exit release is atomic with the membership check. |
| 5 | `local-media:read` fans out with `FanoutEvent::room`, so every room member receives each read request. `targetUserId` only marks the intended reader. | [flows/ws/09-server-media.md](flows/ws/09-server-media.md) | Fixed: SYNC-293. Reads publish with `FanoutEvent::room_target` to the owner; chunks are accepted only from a socket serving the media; the client answers only frames addressed to its uid; `local-media:ready` refuses a non-owner. Previously guests got Unauthorized toasts and moderators got a 502. |
| 6 | `RoomSocket` reconnects after any close, whatever its close code. A client that was kicked, or whose room was deleted, can try to rejoin. | [web/logic/realtime.md](web/logic/realtime.md) | Partly confirmed, medium: SYNC-289. A deleted room is recreated by the rejoin. A kick does not close the socket, but the player, embed and control pages show no notice. Fixed on fix/web-room: a `room:deleted` frame latches `roomGone` (no reconnect), and those pages show a notice on delete and kick. |
| 7 | `logBufferEvent` sends the raw `itemId`, but `telemetry/events.ts` says item ids are always hashed. | [web/logic/telemetry.md](web/logic/telemetry.md) | Confirmed, low: SYNC-290. Fixed: `logBufferEvent` now sends `item.id-hash`. |
| 8 | The router guard awaits `fetchMe()` without a catch. When `GET /api/me` fails, navigation rejects instead of redirecting. `useRoomConnection` makes the same uncaught call on mount. | [web/logic/router.md](web/logic/router.md) | Confirmed, medium: SYNC-291. Also affects the player, embed and control pages. Fixed on fix/web-room: the guard catches the failure and redirects to login; the room, player, embed and control pages show a retry state (`SessionLoadError`). |
| 9 | `src/main.rs` applies the problem normalizer before merging the OTLP and SPA routers, so errors from those routes do not get the `bakasync:problem` format. | [rust/api/02-problem-origin.md](rust/api/02-problem-origin.md) | Confirmed, low: SYNC-295. Fixed: the normalizer now wraps the assembled router (`src/app.rs:build_app`); proof in `tests/app_problem.rs`. |
| 10 | `playlist_preview_limit()` (30 requests per minute per user) is defined but no route uses it. | [rust/ratelimit/01-http-keys.md](rust/ratelimit/01-http-keys.md) | Not a defect: the WS preview path is already rate-limited per room and user. This is dead code. |
| 11 | The in-room Speed setting changes only the local rate. No `playback:rate` is sent, so sync reverts the change. Only `/control` sends a rate. Fixed on fix/web-room: a permitted viewer's Speed pick is sent as `playback:rate` on the room, player and embed pages; viewers without playback rights have no Speed row. | [flows/user-actions/02-playback.md](flows/user-actions/02-playback.md) | Confirmed, medium: SYNC-292 |
| 12 | After an ABR publish, `playableUrl` points at `/hls`, but the client picks the HLS engine only for `.m3u8` URLs. It may not play that URL through HLS. | [flows/user-actions/03-playlist.md](flows/user-actions/03-playlist.md) | Confirmed, high: SYNC-294. Client half fixed: `isHlsSource` covers the ABR master path. The ABR playback e2e is not yet passing: a multi-file ABR share loses the parent's ready flip to the REST add of the next file (row 1, SYNC-285), so the parent stays "resolving". |
| 13 | `YoutubeVideoRenditionList.replace` sets `active` from its `selected` argument. | [web/player/youtube-player.md](web/player/youtube-player.md) | Not a defect: `qualitySelected` is the quality that is actually playing. |
| 14 | A viewer's `participant:update` carrying `error: "code 4"` drew `room:error` `invalid_payload` in the SYNC-300 e2e run. The same frame decodes as a client message, so the cause is later, in presence apply or routing, and is not traced. | [flows/ws/10-web-client.md](flows/ws/10-web-client.md) | Open. Found while wiring player reports; not part of SYNC-300. |

## Unused code

The full verified inventory is in [unused-code.md](unused-code.md): 45 items unused anywhere, 126 used only by tests or benches, and 150 reachable only from other unused code or used only inside their own module. It also lists Valkey keys, SQL columns and WS sender/handler gaps. The list below is the first pass.

- Workers with no production caller: `spawn_reclaim_task` (the variant without shutdown), `ResolveLease`, `HeartbeatGuard`, `with_extract_lock`, `fetch_with_neg_cache`. (`spawn_caption_enrichment` was removed: captions come from the yt-dlp extract.) See [workers/README.md](workers/README.md).
- Store methods with no production caller: `LiveRoomsRepo::rename_record`, `Store::claim_room_slug`, `release_room_slug` (used only through test helpers), `hgetall_many`, `mget_many`, `account_exists`, `tokens::proxy_url`. See [rust/store/README.md](rust/store/README.md).
- Valkey keys that no code writes: `rate:{key}`, `app:alive`, `room:pending-prunes`, `room:{id}:presence`. The legacy `user:*` and `audit:admin` key builders have been unused since SQL took over.
- WS messages the web client never sends: `room:delete`, `playback:loop:video`, `playlist:select` (the server always refuses it), `local-media:webrtc:signal`. (`viewer:remint` is sent by `useLocalSourceRetry.ts:57`; the first pass missed it.) The web client also has no handler for two server-to-client types. See [flows/ws/10-web-client.md](flows/ws/10-web-client.md).
- `initialMediaUrl` (`?media=`) is parsed but no join path reads it. `JoinReject::RateLimited` is defined but never constructed.
- `usePlaylist.renameItem` and `addLocalFile` have no caller.
- `AllowListError::Empty` is never constructed. `is_native_provider` is duplicated in `check.rs` and `classify.rs`. `mint_synthetic_playlist` ignores `MintMeta::playlist_body`.
- Several player component props and one emit are declared but unused. See [web/player/README.md](web/player/README.md).

## Published documents versus code

**Fixed in `0d22ab5`.** AsyncAPI: seven descriptions now describe the code. Both `room:delete` items (who may delete, and the order of steps) were one fix. The `send`/`receive` direction and the binary `local-media:chunk` form stay as they are, because the WS client generator builds `ClientMessage`/`ServerMessage` from them. OpenAPI: all six description deviations are corrected, and `GET /api/thumbnails/{key}` is now documented. The served documents, `/api/ws` and the OTLP proxy stay out of the REST document on purpose. Still open: `room:renamed` has no `ServerMessage` variant, which needs a code change. The pre-fix analysis is kept in [flows/ws/11-asyncapi-check.md](flows/ws/11-asyncapi-check.md) and [flows/http/README.md](flows/http/README.md).

## Stale comments

**Fixed in `fb66c9b`** (merged in `d1870c5`), together with about 30 more of the same kind. Spec-owned comments were fixed in `0d22ab5`. The list below is the original record.

- `dispatch/join.rs`, `join_core.rs` and `store_join.rs` refer to `super::flow`, which does not exist. The "not yet emitted" list in `dispatch/mod.rs` is out of date.
- `crates/api/src/lib.rs` names a `login_throttle` module. The throttle is in `crates/auth/src/throttle.rs`.
- The rate-limit comments in `metrics.rs` say 240/min and 120/min. `http.rs` installs 2400/min and 1200/min.
- The `RoomLimits` comment says `Clone` shares the buckets, but `RoomLimits` does not implement `Clone`.
- `PlaylistImportDialog` says it sends `playlist:import`, but it calls REST import. `playlistDrag.ts` says it sends `playlist:reorder`, but it calls the REST move endpoint.
- The `useRoomFeed.ts` comment says `session:clock` arrives about once per second. The server sends it once per ping, every 20 seconds.
- The `media` crate's `proxy/mod.rs` links to `[store]` and `[token]` modules that do not exist. The `repos/mod.rs` comment says "traits". `sql/migration.rs` says one migration, but there are two.
