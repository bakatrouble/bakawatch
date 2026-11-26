# Unused code inventory

Verified inventory of code with no production consumer, grouped by crate and web area. It extends the "Unused code" section of [findings.md](findings.md) and the per-area pages under `docs/architecture/`.

Method: every `pub`/`pub(crate)` item in `crates/*/src`, `src/`, `tests/` and `benches/` was extracted and each name was searched with ripgrep over the whole workspace (excluding `target/`, `.git/`, `web/node_modules/`, generated web code). References were classified as production code, test/bench code, import/re-export, comment, or string. Class (a) means no reference anywhere; (b) means referenced only by tests, benches or test helpers; (c) means referenced only by another class (a)/(b) item. Web exports were cross-checked with `bunx ts-prune` (read-only) and then verified by ripgrep, because ts-prune cannot see Vue templates.

No crate was built or linted for this inventory (other agents were building); no source file was edited. Items that oas-forge consumes from doc comments, serde consumes from string attributes, or `format!` captures were treated as live and are listed under Uncertain.

## SYNC-304 status

Applied on `integrate/drain` (commit "SYNC-304: ..."). Rows marked **Removed in SYNC-304** were deleted, with the tests that covered only them. Rows marked "Not removed" or "Kept" keep their code, for the reason on the row.

- Removed: the 33 class (a) rows above and the three class (b) duplicates named in the task (`apply_duration_result`, `load_preview`, `caller_may_use`). The duplicates' callers moved to the live paths: `stamp_duration` (now `pub`, so the duration tests call it), `load_import_preview` (REST import) and `preview_json`.
- Cascade removals (not inventory rows): `CLAIM_SLUG_SCRIPT` and its `ops` re-export, `EXISTS_SCRIPT`, and the unused imports they left.
- Left as class (b) after the removals: `preview_get` (now tests only), `PlaylistItem::ingest_error`, `usePlaylist.addLocalFile`.
- Not removed: the AirPlay probe and icons (backlog). The narrow settings menu is no longer dead: `SkinSettingsMenu` reads `compact` and `tiny` (settings-menu merge), so its Unwired "Decisions" row is stale.
- Area reference pages under `docs/architecture/rust/*`, `web/*` and `flows/*` still describe some removed symbols (for example `rust/store/02-valkey-connection.md`, `rust/realtime/playlist-preview.md`, `rust/api/05-routes-media.md`). They are not yet updated.
- The Summary counts below are the pre-SYNC-304 inventory.

## Rust — class (a): no reference anywhere

| Item | Kind | File:line | Class | Evidence | Suggested action |
| --- | --- | --- | --- | --- | --- |
| `Store::account_exists` | method | `crates/store/src/valkey/conn/strings.rs:21` | a | rg: only definition plus the metric-label string "account_exists" | **Removed in SYNC-304** (was: remove; the SQL/Valkey path that used it is gone) |
| `Store::mget_many` | method | `crates/store/src/valkey/conn/strings.rs:121` | a | rg: only definition | **Removed in SYNC-304** (was: remove; the SQL/Valkey path that used it is gone) |
| `Store::hgetall_many` | method | `crates/store/src/valkey/conn/hash.rs:47` | a | rg: only definition | **Removed in SYNC-304** (was: remove; the SQL/Valkey path that used it is gone) |
| `MediaCacheRepo::viewer_touch` | method | `crates/store/src/repos/media.rs:120` | a | rg: only definition | **Removed in SYNC-304** (was: remove) |
| `LiveRoomsRepo::rename_record` | method | `crates/store/src/repos/live/slug.rs:59` | a | rg: only definition (SQL RoomsRepo::rename_room is the live path) | **Removed in SYNC-304** (was: remove) |
| `Store::claim_room_slug` | method | `crates/store/src/store/ops.rs:35` | a | rg: only definition; no test reference either | **Removed in SYNC-304** (was: remove) |
| `Store::key_exists` | method | `crates/store/src/store/ops.rs:349` | a | rg: only definition; both callers use set_contains | **Removed in SYNC-304** (was: remove; set_contains covers the live checks) |
| `Kv::srem` | method | `crates/store/src/test_helpers.rs:241` | a | rg: no reference, not even tests (the test helper module itself is behind cfg(test)/test-helpers) | **Removed in SYNC-304** (was: remove from the test helper (unused even by tests)) |
| `connect_test_store_with_timeout` | function | `crates/store/src/test_helpers.rs:58` | a | rg: no reference anywhere, including the helper module itself | **Removed in SYNC-304** (was: remove from the test helper) |
| `unique_test_key` | function | `crates/store/src/test_helpers.rs:109` | a | rg: no reference anywhere | **Removed in SYNC-304** (was: remove from the test helper) |
| `connect_sql` | function | `crates/store/src/test_helpers.rs:135` | a | rg: no reference anywhere; callers use connect_sql_only/sqlite_test_url | **Removed in SYNC-304** (was: remove from the test helper) |
| `spawn_caption_enrichment` | function | `crates/media/src/resolve/enrich.rs:46` | a | rg: only definition and a module-doc link; enrich_captions is called only from here | **Not removed** — Already gone before SYNC-304: absent on `integrate/drain`. |
| `with_extract_lock` | function | `crates/media/src/ytdlp/lock.rs:119` | a | rg: only definition, its mod.rs re-export line, and its body's call to with_extract_lock_impl | **Not removed** — Kept: yt-dlp single-flight backlog item. |
| `playlist_preview_limit` | function | `crates/api/src/ratelimit_layers.rs:98` | a | rg: only definition (findings #10) | **Removed in SYNC-304** (was: remove) |
| `production_router` | function | `crates/api/src/routes/media_check.rs:161` | a | rg: only definition and a doc link; production uses production_router_with_metrics | **Removed in SYNC-304** (was: remove) |
| `remember_pending` | function | `crates/auth/src/oidc/complete.rs:230` | a | rg: only definition; save_pending is called through the OIDC flow directly | **Removed in SYNC-304** (was: remove) |
| `RoomLimits::retain_recent` | method | `crates/ratelimit/src/room.rs:204` | a | rg: only definition; the inner DashMap retain_recent calls are the same-file ones | **Removed in SYNC-304** (was: remove) |
| `RoomLimits::key_count` | method | `crates/ratelimit/src/room.rs:216` | a | rg: only definition and a health.rs doc comment | **Removed in SYNC-304** (was: remove) |
| `PREVIEW_MESSAGE_TYPE` | const | `crates/realtime/src/playlist/preview.rs:45` | a | rg: only definition; the literal "playlist:preview" is used instead | **Removed in SYNC-304** (was: remove, or use it in the router/dispatch registration instead of the duplicated literals) |
| `PREVIEW_RESULT_TYPE` | const | `crates/realtime/src/playlist/preview.rs:47` | a | rg: only definition; the literal is used in the dispatch registry | **Removed in SYNC-304** (was: remove, or use it in the router/dispatch registration instead of the duplicated literals) |
| `PLAYLIST_MESSAGE_TYPES` | const | `crates/realtime/src/playlist/cmd.rs:74` | a | rg: only definition; the router registers the types separately | **Not removed** — Kept: Uncertain (router registration candidate). |
| `RegisterRequest` | type alias | `crates/schema/src/http/account.rs:19` | a | rg: only definition; handlers use Credentials directly | **Removed in SYNC-304** (was: remove alias; use the underlying type) |
| `DisplayNameRequest` | type alias | `crates/schema/src/http/account.rs:80` | a | rg: only definition; handlers use DisplayNameBody directly | **Removed in SYNC-304** (was: remove alias; use the underlying type) |
| `DisplayNameResponse` | type alias | `crates/schema/src/http/account.rs:83` | a | rg: only definition; handlers use DisplayNameBody directly | **Removed in SYNC-304** (was: remove alias; use the underlying type) |
| `ServerMessage::room_snapshot_with` | method | `crates/schema/src/ws/server/message.rs:98` | a | rg: only definition; production builds RoomSnapshotMessage::new directly | **Removed in SYNC-304** (was: remove) |
| `PlaylistItem::ingest_error` | method | `crates/schema/src/room/state.rs:147` | a | rg: only definition | **Not removed** — Not removed: now used by `player_writeback_tests.rs`, so it is no longer unused. |
| `AllowListError::Empty` | enum variant | `crates/egress/src/guard.rs:124` | a | rg: never constructed; empty entries are skipped at guard.rs:159 | **Not removed** — Kept: Uncertain (public error surface). |
| `JoinReject::RateLimited` | enum variant | `crates/realtime/src/dispatch/join.rs:69` | a | rg: only its code() match arm and one test assertion (findings #29) | **Not removed** — Not removed: now constructed by `store_join.rs` (wired after SYNC-297). |

## Rust — class (b): referenced only by tests, benches or test helpers

| Item | Kind | File:line | Class | Evidence | Suggested action |
| --- | --- | --- | --- | --- | --- |
| `fake` | function | `crates/api/src/routes/health.rs:122` | b | public test constructor in production code; only routes tests use it | keep if part of the tested public/test-helper surface, otherwise remove |
| `session_uid` | function | `crates/auth/src/admin/mod.rs:277` | b | no production reference; tests at `tests/me_router.rs:125` | keep if part of the tested public/test-helper surface, otherwise remove |
| `session_caller` | function | `crates/auth/src/caller.rs:77` | b | no production reference; tests at `tests/auth_caller.rs:16` | keep if part of the tested public/test-helper surface, otherwise remove |
| `test_session` | function | `crates/auth/src/session/mod.rs:28` | b | behind the auth `test-helpers` feature; tests only | keep if part of the tested public/test-helper surface, otherwise remove |
| `assert_public_http_url` | function | `crates/egress/src/guard.rs:294` | b | no production reference; tests at `crates/egress/tests/unit/tests.rs:39` | keep if part of the tested public/test-helper surface, otherwise remove |
| `assert_public_http_url_resolved` | function | `crates/egress/src/guard.rs:335` | b | no production reference; tests at `crates/egress/tests/unit/tests.rs:41` | keep if part of the tested public/test-helper surface, otherwise remove |
| `ffprobe_available` | function | `crates/media/src/ffprobe.rs:75` | b | no production reference; tests at `crates/media/tests/ffprobe_timeout.rs:22` | keep if part of the tested public/test-helper surface, otherwise remove |
| `pending_count` | function | `crates/media/src/local/relay.rs:95` | b | no production reference; tests at `tests/local_chunk_binary.rs:123` | keep if part of the tested public/test-helper surface, otherwise remove |
| `with_ttl` | function | `crates/media/src/proxy/hls.rs:75` | b | no production reference; tests at `crates/media/tests/unit/proxy/tests/hls.rs:238` | keep if part of the tested public/test-helper surface, otherwise remove |
| `ytdlp_format_args` | function | `crates/media/src/resolve/ladder.rs:44` | b | no production reference; tests at `crates/media/tests/unit/resolve/ladder.rs:23` | keep if part of the tested public/test-helper surface, otherwise remove |
| `parse_master_playlist` | function | `crates/media/src/resolve/paired_hls.rs:208` | b | no production reference; tests at `crates/media/tests/unit/resolve/paired_hls.rs:72` | keep if part of the tested public/test-helper surface, otherwise remove |
| `ffmpeg_available` | function | `crates/media/src/thumbnail/mod.rs:63` | b | no production reference; tests at `crates/media/tests/unit/thumbnail/tests.rs:11` | keep if part of the tested public/test-helper surface, otherwise remove |
| `upstream_client` | function | `crates/media/src/upstream.rs:74` | b | no production reference; tests at `crates/media/tests/unit/upstream.rs:4` | keep if part of the tested public/test-helper surface, otherwise remove |
| `fetch_with_neg_cache` | function | `crates/media/src/ytdlp/neg_cache.rs:39` | b | no production reference; tests at `tests/ytdlp_backend.rs:27` | keep if part of the tested public/test-helper surface, otherwise remove |
| `keyed_limit` | function | `crates/ratelimit/src/http.rs:58` | b | no production reference; tests at `crates/ratelimit/tests/unit/http.rs:87` | keep if part of the tested public/test-helper surface, otherwise remove |
| `with_trusted_proxies` | function | `crates/ratelimit/src/keys.rs:33` | b | no production reference; tests at `crates/ratelimit/tests/unit/keys.rs:38` | keep if part of the tested public/test-helper surface, otherwise remove |
| `sub_count` | function | `crates/realtime/src/hub/room_cache.rs:48` | b | no production reference; tests at `crates/realtime/tests/unit/hub/ticker.rs:127` | keep if part of the tested public/test-helper surface, otherwise remove |
| `member_count` | function | `crates/realtime/src/hub/rooms.rs:92` | b | no production reference; tests at `crates/realtime/tests/unit/hub/rooms.rs:12` | keep if part of the tested public/test-helper surface, otherwise remove |
| `set_join_password` | function | `crates/realtime/src/identity/argon.rs:93` | b | no production reference; tests at `crates/realtime/tests/unit/dispatch/join_core.rs:97` | keep if part of the tested public/test-helper surface, otherwise remove |
| `verify_join_password_async` | function | `crates/realtime/src/identity/argon.rs:140` | b | no production reference; tests at `crates/realtime/tests/unit/identity/argon/mod.rs:90` | keep if part of the tested public/test-helper surface, otherwise remove |
| `generate_secret` | function | `crates/realtime/src/identity/mod.rs:44` | b | no production reference; tests at `crates/realtime/tests/unit/identity/tests.rs:10` | keep if part of the tested public/test-helper surface, otherwise remove |
| `verify_identity` | function | `crates/realtime/src/identity/mod.rs:105` | b | no production reference; tests at `crates/realtime/tests/unit/identity/tests.rs:55` | keep if part of the tested public/test-helper surface, otherwise remove |
| `preview_not_found_event` | function | `crates/realtime/src/playlist/import.rs:133` | b | no production reference; tests at `tests/playlist_import.rs:28` | keep if part of the tested public/test-helper surface, otherwise remove |
| `invalid_payload_event` | function | `crates/realtime/src/playlist/import.rs:139` | b | no production reference; tests at `tests/playlist_import.rs:27` | keep if part of the tested public/test-helper surface, otherwise remove |
| `load_preview` | function | `crates/realtime/src/playlist/preview.rs:368` | b | no production reference; tests at `tests/playlist_import.rs:31` | **Removed in SYNC-304** (was: keep if part of the tested public/test-helper surface, otherwise remove) |
| `caller_may_use` | function | `crates/realtime/src/playlist/preview.rs:384` | b | no production reference; tests at `tests/playlist_preview.rs:26` | **Removed in SYNC-304** (was: keep if part of the tested public/test-helper surface, otherwise remove) |
| `apply_duration_result` | function | `crates/realtime/src/resolve/duration.rs:92` | b | no production reference; tests at `crates/realtime/tests/unit/resolve/duration/tests.rs:9` | **Removed in SYNC-304** (was: keep if part of the tested public/test-helper surface, otherwise remove) |
| `should_spawn_reclaim` | function | `crates/realtime/src/resolve/reclaim.rs:32` | b | no production reference; tests at `crates/realtime/tests/unit/resolve/reclaim.rs:242` | keep if part of the tested public/test-helper surface, otherwise remove |
| `record_ownership_transfer` | function | `crates/realtime/src/room/actionlog.rs:109` | b | no production reference; tests at `crates/realtime/tests/unit/room/actionlog.rs:76`. The prune path logs through `transfer_ownership_on_prune` (SYNC-299), so this helper has no reason-carrying caller | keep if part of the tested public/test-helper surface, otherwise remove |
| `DEFAULT_SWEEP_INTERVAL_SECS` | const | `crates/realtime/src/room/lifecycle/sweep.rs:36` | b | no production reference; tests at `tests/realtime_sweep.rs:15` | keep if part of the tested public/test-helper surface, otherwise remove |
| `transfer_ownership_on_prune` | function | `crates/realtime/src/room/ownership.rs:97` | used | wired by SYNC-299: `room::lifecycle::prune::prune_once` | none |
| `apply_seek` | function | `crates/realtime/src/room/playback/mod.rs:190` | b | no production reference; tests at `crates/realtime/tests/unit/room/playback/wait_tests.rs:9` | keep if part of the tested public/test-helper surface, otherwise remove |
| `LoginRequest` | type | `crates/schema/src/http/account.rs:22` | b | no production reference; tests at `tests/admin_users/patch_tests.rs:76` | keep if part of the tested public/test-helper surface, otherwise remove |
| `OwnedRoomsProblem` | type | `crates/schema/src/http/system.rs:50` | b | no production reference; tests at `crates/api/tests/unit/routes/http_problem/problem_schema_tests.rs:56` | keep if part of the tested public/test-helper surface, otherwise remove |
| `decode_command` | function | `crates/schema/src/shared/playback/command.rs:289` | b | no production reference; tests at `tests/playback_cmds.rs:28` | keep if part of the tested public/test-helper surface, otherwise remove |
| `decode_playlist_command` | function | `crates/schema/src/shared/playlist/command.rs:167` | b | no production reference; tests at `tests/realtime_first_play.rs:28` | keep if part of the tested public/test-helper surface, otherwise remove |
| `room_snapshot` | function | `crates/schema/src/ws/server/message.rs:89` | b | no production reference; tests at `crates/schema/tests/unit/ws/server/message.rs:14` | keep if part of the tested public/test-helper surface, otherwise remove |
| `room_control_structure` | function | `crates/schema/src/ws/server/message.rs:104` | b | no production reference; tests at `crates/schema/tests/unit/ws/server/message.rs:15` | keep if part of the tested public/test-helper surface, otherwise remove |
| `room_control_playback` | function | `crates/schema/src/ws/server/message.rs:110` | b | no production reference; tests at `crates/schema/tests/unit/ws/server/message.rs:16` | keep if part of the tested public/test-helper surface, otherwise remove |
| `room_deleted` | function | `crates/schema/src/ws/server/message.rs:116` | b | no production reference; tests at `crates/schema/tests/unit/ws/server/message.rs:17` | keep if part of the tested public/test-helper surface, otherwise remove |
| `room_kicked` | function | `crates/schema/src/ws/server/message.rs:122` | b | no production reference; tests at `crates/schema/tests/unit/ws/server/message.rs:18` | keep if part of the tested public/test-helper surface, otherwise remove |
| `join_rejected` | function | `crates/schema/src/ws/server/message.rs:128` | b | no production reference; tests at `crates/schema/tests/unit/ws/server/message.rs:19` | keep if part of the tested public/test-helper surface, otherwise remove |
| `admission_changed` | function | `crates/schema/src/ws/server/message.rs:134` | b | no production reference; tests at `crates/schema/tests/unit/ws/server/message.rs:20` | keep if part of the tested public/test-helper surface, otherwise remove |
| `presence_batch` | function | `crates/schema/src/ws/server/message.rs:163` | b | no production reference; tests at `crates/schema/tests/unit/ws/server/message.rs:23` | keep if part of the tested public/test-helper surface, otherwise remove |
| `room_error` | function | `crates/schema/src/ws/server/message.rs:170` | b | no production reference; tests at `crates/schema/tests/unit/ws/server/message.rs:24` | keep if part of the tested public/test-helper surface, otherwise remove |
| `room_error_with_reason` | function | `crates/schema/src/ws/server/message.rs:176` | b | no production reference; tests at `crates/schema/tests/unit/ws/server/message.rs:25` | keep if part of the tested public/test-helper surface, otherwise remove |
| `preview_result` | function | `crates/schema/src/ws/server/message.rs:182` | b | no production reference; tests at `crates/schema/tests/unit/ws/server/message.rs:26` | keep if part of the tested public/test-helper surface, otherwise remove |
| `local_media_read` | function | `crates/schema/src/ws/server/message.rs:198` | b | no production reference; tests at `crates/schema/tests/unit/ws/server/message.rs:27` | keep if part of the tested public/test-helper surface, otherwise remove |
| `local_media_ready_reply` | function | `crates/schema/src/ws/server/message.rs:226` | b | **Removed in SYNC-294**: the S2C ABR reply was deleted with ABR sharing | removed in SYNC-294 |
| `run_storage_contract` | function | `crates/store/src/contract.rs:74` | b | no production reference; tests at `crates/store/tests/unit/sql/tests.rs:16` (test support API) | keep if part of the tested public/test-helper surface, otherwise remove |
| `slug_indexed` | function | `crates/store/src/repos/live/slug.rs:113` | b | no production reference; tests at `tests/realtime_sweep.rs:155` | keep if part of the tested public/test-helper surface, otherwise remove |
| `viewer_get` | function | `crates/store/src/repos/media.rs:91` | b | no production reference; tests at `tests/valkey_scripts/session_tests.rs:54` | keep if part of the tested public/test-helper surface, otherwise remove |
| `connect_sql_only` | function | `crates/store/src/sql/mod.rs:126` | b | no production reference; tests at `crates/store/src/test_helpers.rs:130` (test support API) | keep if part of the tested public/test-helper surface, otherwise remove |
| `PROXY_PATH_PREFIX` | const | `crates/store/src/tokens.rs:22` | b | no production reference; tests at `crates/realtime/tests/unit/resolve/stale_refresh/tests.rs:199` | keep if part of the tested public/test-helper surface, otherwise remove |
| `client_msg` | function | `crates/store/src/valkey/conn/mod.rs:62` | b | no production reference; tests at `tests/store_timeouts.rs:47` (test support API) | keep if part of the tested public/test-helper surface, otherwise remove |
| `with_key_prefix` | function | `crates/store/src/valkey/conn/mod.rs:138` | b | no production reference; tests at `tests/store_timeouts.rs:90` (test support API) | keep if part of the tested public/test-helper surface, otherwise remove |
| `user_index` | function | `crates/store/src/valkey/keys.rs:48` | b | no production reference; tests at `crates/store/tests/unit/valkey/keys.rs:11` | keep if part of the tested public/test-helper surface, otherwise remove |
| `user_oidc_index` | function | `crates/store/src/valkey/keys.rs:83` | b | no production reference; tests at `crates/store/tests/unit/valkey/keys.rs:20` | keep if part of the tested public/test-helper surface, otherwise remove |
| `audit_admin` | function | `crates/store/src/valkey/keys.rs:89` | b | no production reference; tests at `crates/store/tests/unit/valkey/keys.rs:23` | keep if part of the tested public/test-helper surface, otherwise remove |
| `app_alive` | function | `crates/store/src/valkey/keys.rs:229` | b | no production reference; tests at `crates/store/tests/unit/valkey/keys.rs:70` | keep if part of the tested public/test-helper surface, otherwise remove |
| `with_socket_config` | function | `crates/ws/src/lib.rs:87` | b | no production reference; tests at `tests/ws_transport.rs:77` | keep if part of the tested public/test-helper surface, otherwise remove |
| `ResolveLease` | struct | `crates/media/src/ytdlp/lease.rs:22` | b | production path uses try_acquire in first_play; type and methods only in tests/ytdlp_backend.rs | keep with the tested lease API or remove the unused lifecycle wrapper |
| `ResolveLease::begin` | method | `crates/media/src/ytdlp/lease.rs:69` | b | no caller at all; tests call begin_with | keep with the tested lease API or remove the unused lifecycle wrapper |
| `ResolveLease::finish` | method | `crates/media/src/ytdlp/lease.rs:81` | b | only the tests call it through begin_with | keep with the tested lease API or remove the unused lifecycle wrapper |

## Rust — class (c): referenced only from other unused code

| Item | Kind | File:line | Class | Evidence | Suggested action |
| --- | --- | --- | --- | --- | --- |
| `Store::release_room_slug` | method | `crates/store/src/store/ops.rs:53` | c | only caller is LiveRoomsRepo::release_slug (same crate), whose only caller is realtime lifecycle::slugs::release_slug, itself only referenced by tests | remove together with the caller chain |
| `LiveRoomsRepo::release_slug` | method | `crates/store/src/repos/live/slug.rs:101` | c | only caller is realtime lifecycle::slugs::release_slug; that function has no production caller and 23 test references | remove together with the caller chain |
| `MediaCacheRepo::read_failure` | method | `crates/store/src/repos/media.rs:167` | c | only caller is fetch_with_neg_cache, which is test-only | remove together with the caller chain |
| `MediaCacheRepo::write_failure` | method | `crates/store/src/repos/media.rs:171` | c | only caller is fetch_with_neg_cache, which is test-only | remove together with the caller chain |
| `enrich_captions` | function | `crates/media/src/resolve/enrich.rs:25` | c | production caller is spawn_caption_enrichment (class a); otherwise tests only | remove together with the caller chain |
| `HeartbeatGuard (and start/stop)` | struct | `crates/media/src/ytdlp/heartbeat.rs:13` | c | callers are with_extract_lock (class a) and ResolveLease (class b/test-only) | remove together with the caller chain |
| `with_extract_lock_impl` | function | `crates/media/src/ytdlp/lock.rs:78` | c | caller is with_extract_lock (class a); otherwise tests only | remove together with the caller chain |
| `ytdlp_neg` | key builder | `crates/store/src/valkey/keys.rs:156` | c | writers/readers are read_failure/write_failure, reachable only from the test-only fetch_with_neg_cache | remove together with the caller chain |
| `PlaybackOp::from_message_type` | method | `crates/schema/src/shared/playback/command.rs:60` | c | only caller is `decode_command` (class b, test-only); otherwise tests | remove with decode_command, or use it in the production decoder |

## Valkey keys without a production writer or reader

Key builders live in `crates/store/src/valkey/keys.rs`; the table was rebuilt from call sites, not copied from the docs.

| Key | Builder | File:line | Missing side | Evidence | Suggested action |
| --- | --- | --- | --- | --- | --- |
| `user:index` | `user_index` | `crates/store/src/valkey/keys.rs:48` | writer and reader | rg: only crates/store/tests/unit/valkey/keys.rs references the builder | remove builder |
| `user:{uid}:oidc` | `user_oidc_index` | `crates/store/src/valkey/keys.rs:83` | writer and reader | rg: only the keys unit test references it | remove builder |
| `audit:admin` | `audit_admin` | `crates/store/src/valkey/keys.rs:89` | writer and reader | rg: only the keys unit test; AuditRepo writes/reads SQL `audits` | remove builder |
| `rate:{key}` | `rate_limit` | `crates/store/src/valkey/keys.rs:223` | writer and reader | no `keys::rate_limit` call site anywhere (the HTTP governor is in-process) | remove builder |
| `app:alive` | `app_alive` | `crates/store/src/valkey/keys.rs:229` | writer and reader | no `keys::app_alive` call site anywhere | remove builder |
| `room:pending-prunes` | `room_pending_prunes` | `crates/store/src/valkey/keys.rs:33` | writer and reader | wired by SYNC-299: `Store::mark_room_pending_prune` (owner departure) and `Store::pending_prunes_due` (prune pass) | none |
| `room:{id}:presence` | `room_presence` | `crates/store/src/valkey/keys.rs:21` | writer and reader | only the delete garbage list names it; presence is in the room JSON | remove builder and the delete-list entry |
| `media:ytdlp:neg:{hash}` | `ytdlp_neg` | `crates/store/src/valkey/keys.rs:156` | production writer and reader | only MediaCacheRepo::read_failure/write_failure, reached only by test-only fetch_with_neg_cache | remove with the negative-cache feature or wire it into the live extractor |
| `user:{uid}`, `user:name:*`, `user:{uid}:identities` | `user`, `user_name`, `user_identities` | `crates/store/src/valkey/keys.rs:39` | Valkey writer and reader | builders are called by account_keys, but the SQL claim path only extracts the lowercase name; no HSET/SET/SADD writes these keys | keep the builders only if the legacy layout is still supported; otherwise remove with account_keys |

## SQL columns never read

| Column | Table | File:line | Evidence | Suggested action |
| --- | --- | --- | --- | --- |
| `created_at` | `rooms` | `crates/store/src/sql/entities/room.rs:24` | set by durable_insert; no `Column::CreatedAt` read and row mapping/listing uses `owner_updated_at` from state_json | drop the column, or start reading it for listings/audit |
| `display_name` | `rooms` | `crates/store/src/sql/entities/room.rs:19` | written by insert/CAS; listings read the display name from state_json, no query filters or selects this column | drop the column, or start reading it for listings/audit |
| `permanent` | `rooms` | `crates/store/src/sql/entities/room.rs:18` | only written by insert/CAS; sweep/listing logic reads `permanent` from state_json | drop the column, or start reading it for listings/audit |
| `updated_at` | `rooms` | `crates/store/src/sql/entities/room.rs:25` | written on insert/CAS; CAS fences on `revision`, no read of this column | drop the column, or start reading it for listings/audit |
| `created_at` | `identities` | `crates/store/src/sql/entities/identity.rs:19` | written on insert and never selected or mapped | drop the column, or start reading it for listings/audit |

## Cargo features

No feature is defined without being enabled. Every `test-helpers` feature is enabled by a dev-dependency or by the root test dependencies: root `[dev-dependencies]` enables store/media/ws/realtime/api/auth, `crates/ws` enables realtime, `crates/realtime` enables store, and `crates/store` enables itself for its external unit test target. `crates/auth`'s optional `axum`/`base64`/`hmac`/`sha2` are pulled only through its `test-helpers` feature and are used by the FakeIdp.

## Web — exported symbols never imported

Evidence for every row: the declaration is exported, but no file under `web/src` (generated code excluded) imports or otherwise consumes it. Class (a) has no reference even in tests; (b) is referenced only by `*.test.ts`; (c) is used only inside its defining module, so the export is unnecessary. `ts-prune` was run read-only and agreed on the non-Vue items.

### API layer (`web/src/api`)

| Item | Kind | File:line | Class | Evidence | Suggested action |
| --- | --- | --- | --- | --- | --- |
| `MeApiUser` | interface | `web/src/api/http/account.ts:24` | c | only re-exported from the api barrel; no importer anywhere | drop from the barrel; keep the definition (used inside its module) |
| `MeApiResponse` | interface | `web/src/api/http/account.ts:30` | c | only re-exported from the api barrel; no importer anywhere | drop from the barrel; keep the definition (used inside its module) |
| `DeleteAccountInput` | interface | `web/src/api/http/account.ts:166` | c | only re-exported from the api barrel; no importer anywhere | drop from the barrel; keep the definition (used inside its module) |
| `AdminApiUser` | interface | `web/src/api/http/admin.ts:15` | c | only re-exported from the api barrel; no importer anywhere | drop from the barrel; keep the definition (used inside its module) |
| `AuthApiUser` | interface | `web/src/api/http/auth.ts:25` | c | only re-exported from the api barrel; no importer anywhere | drop from the barrel; keep the definition (used inside its module) |
| `isAuthUser` | function | `web/src/api/http/auth.ts:218` | c | only re-exported from the api barrel; no importer anywhere | drop from the barrel; keep the definition (used inside its module) |
| `MediaCheckSuccess` | interface | `web/src/api/http/media.ts:17` | c | only re-exported from the api barrel; no importer anywhere | drop from the barrel; keep the definition (used inside its module) |
| `MediaCheckFailure` | interface | `web/src/api/http/media.ts:30` | c | only re-exported from the api barrel; no importer anywhere | drop from the barrel; keep the definition (used inside its module) |
| `MediaCheckApiResponse` | type | `web/src/api/http/media.ts:37` | c | only re-exported from the api barrel; no importer anywhere | drop from the barrel; keep the definition (used inside its module) |
| `PROBLEM_TYPE_PREFIX` | const | `web/src/api/http/problem.ts:7` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `ProblemError` | class | `web/src/api/http/problem.ts:40` | c | only re-exported from the api barrel; no importer anywhere | drop from the barrel; keep the definition (used inside its module) |
| `MyRoomCurrentItem` | interface | `web/src/api/http/rooms.ts:33` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `useMeQuery` | const | `web/src/api/queries.ts:19` | a | no reference in web/src, including tests | **Removed in SYNC-304** (was: remove) |
| `useMyRoomsQuery` | const | `web/src/api/queries.ts:31` | a | no reference in web/src, including tests | **Removed in SYNC-304** (was: remove) |
| `SiteRole` | type | `web/src/api/types.ts:5` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `PlaybackMode` | type | `web/src/api/types.ts:7` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `PlaylistPreview` | interface | `web/src/api/types.ts:41` | a | no reference in web/src, including tests | **Removed in SYNC-304** (was: remove) |
| `RoomSummary` | interface | `web/src/api/types.ts:48` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |

### Composables (`web/src/composables`)

| Item | Kind | File:line | Class | Evidence | Suggested action |
| --- | --- | --- | --- | --- | --- |
| `formatPosition` | function | `web/src/composables/actionLogLabel.ts:24` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `humanizeCode` | function | `web/src/composables/actionLogLabel.ts:49` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `ProbedMedia` | interface | `web/src/composables/localMediaFiles.ts:187` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `FileInputOpen` | type | `web/src/composables/localMediaFiles.ts:256` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `thumbnailFor` | function | `web/src/composables/playlistDrag.ts:12` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `ThumbnailItem` | interface | `web/src/composables/playlistDrag.ts:20` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `PlaylistRow` | interface | `web/src/composables/playlistDrag.ts:36` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `ImportableEntry` | interface | `web/src/composables/playlistImport.ts:3` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `SHEET_CLOSE_FRACTION` | const | `web/src/composables/useBottomSheet.ts:17` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `SHEET_FLICK_PX_PER_MS` | const | `web/src/composables/useBottomSheet.ts:19` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `PILL_DRAG_PX` | const | `web/src/composables/useBottomSheet.ts:21` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `SheetRelease` | interface | `web/src/composables/useBottomSheet.ts:23` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `shouldCloseSheet` | function | `web/src/composables/useBottomSheet.ts:33` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `shouldOpenSheet` | function | `web/src/composables/useBottomSheet.ts:42` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `BottomSheetOptions` | interface | `web/src/composables/useBottomSheet.ts:46` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `WAIT_TOAST_ID` | const | `web/src/composables/useBufferingWaitToast.ts:11` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `BufferingWaitToastOptions` | interface | `web/src/composables/useBufferingWaitToast.ts:13` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `CONNECTION_TOAST_ID` | const | `web/src/composables/useConnectionToast.ts:8` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `FIRST_CONNECT_NOTICE_MS` | const | `web/src/composables/useConnectionToast.ts:10` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `ConnectionToastOptions` | interface | `web/src/composables/useConnectionToast.ts:12` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `CursorPointerOptions` | interface | `web/src/composables/useCursorPointer.ts:20` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `HashIdentity` | interface | `web/src/composables/useHashIdentity.ts:7` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `ABR_MAX_FILES` | const | `web/src/composables/useLocalAbr.ts:24` | c | only same-file references; never imported | **Removed in SYNC-294** (file deleted with ABR sharing) |
| `AbrShareResult` | interface | `web/src/composables/useLocalAbr.ts:26` | c | only same-file references; never imported | **Removed in SYNC-294** (file deleted with ABR sharing) |
| `LocalAbrController` | type | `web/src/composables/useLocalAbr.ts:183` | a | no reference in web/src, including tests | **Removed in SYNC-304** (was: remove); the file itself is removed in SYNC-294 |
| `LocalShareResult` | interface | `web/src/composables/useLocalShare.ts:66` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `RestoreCandidate` | interface | `web/src/composables/useLocalShare.ts:72` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `SourceRetryAction` | type | `web/src/composables/useLocalSourceRetry.ts:9` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `decideSourceRetry` | function | `web/src/composables/useLocalSourceRetry.ts:12` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `PHONE_LANDSCAPE_QUERY` | const | `web/src/composables/useMobileRoomLayout.ts:11` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `VolumeTarget` | interface | `web/src/composables/usePlayerVolume.ts:11` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `PRESENCE_HEARTBEAT_MS` | const | `web/src/composables/usePresenceReporter.ts:15` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `PRESENCE_DRIFT_MS` | const | `web/src/composables/usePresenceReporter.ts:17` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `IDLE_PRESENCE` | const | `web/src/composables/usePresenceReporter.ts:21` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `PresenceReporterOptions` | interface | `web/src/composables/usePresenceReporter.ts:28` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `RoomFeedHandlers` | interface | `web/src/composables/useRoomConnection.ts:23` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `RoomConnectionBindings` | interface | `web/src/composables/useRoomConnection.ts:31` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `RoomConnectionOptions` | interface | `web/src/composables/useRoomConnection.ts:41` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `describeRoomErrorToast` | function | `web/src/composables/useRoomErrorToast.ts:21` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `RoomErrorToastOptions` | interface | `web/src/composables/useRoomErrorToast.ts:51` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `PlaybackSendType` | type | `web/src/composables/useRoomPlayback.ts:9` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `RoomSecurity` | interface | `web/src/composables/useRoomSecurity.ts:29` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `defaultRoomSecurity` | const | `web/src/composables/useRoomSecurity.ts:36` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `extractRoomSecurity` | function | `web/src/composables/useRoomSecurity.ts:53` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `SponsorBlockPatchInput` | interface | `web/src/composables/useRoomSecurity.ts:73` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `RoomSecurityOptions` | interface | `web/src/composables/useRoomSecurity.ts:78` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `RoomShellElements` | interface | `web/src/composables/useRoomShell.ts:14` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `SWIPE_THRESHOLD_PX` | const | `web/src/composables/useRoomSidePanel.ts:13` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `RoomSidePanelOptions` | interface | `web/src/composables/useRoomSidePanel.ts:15` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `PROGRESS_TOAST_ICON` | const | `web/src/composables/useRoomToast.ts:11` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `RoomToastAction` | interface | `web/src/composables/useRoomToast.ts:14` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `RoomProgressToast` | interface | `web/src/composables/useRoomToast.ts:19` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `RoomToastColor` | type | `web/src/composables/useRoomToast.ts:25` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `SIDEBAR_STORAGE_KEY` | const | `web/src/composables/useSidebarCollapsed.ts:6` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `SidebarStoredState` | type | `web/src/composables/useSidebarCollapsed.ts:8` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `serializeSidebarState` | function | `web/src/composables/useSidebarCollapsed.ts:10` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `resolveSidebarCollapsed` | function | `web/src/composables/useSidebarCollapsed.ts:19` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `SPONSOR_SKIPPING_TOAST_ID` | const | `web/src/composables/useSponsorBlockToasts.ts:11` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `SPONSOR_SKIPPED_TOAST_ID` | const | `web/src/composables/useSponsorBlockToasts.ts:12` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `SPONSOR_SKIPPED_TOAST_MS` | const | `web/src/composables/useSponsorBlockToasts.ts:14` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `SponsorToastOptions` | interface | `web/src/composables/useSponsorBlockToasts.ts:16` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `ViewerMediaPreferencesOptions` | interface | `web/src/composables/useViewerMediaPreferences.ts:41` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `ViewerMediaPreferences` | type | `web/src/composables/useViewerMediaPreferences.ts:297` | a | no reference in web/src, including tests | **Removed in SYNC-304** (was: remove) |

### Components and component helpers (`web/src/components`)

| Item | Kind | File:line | Class | Evidence | Suggested action |
| --- | --- | --- | --- | --- | --- |
| `RoomPlayerMediaEventsOptions` | interface | `web/src/components/player/room/useRoomPlayerMediaEvents.ts:12` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `RoomPlayerSyncOptions` | interface | `web/src/components/player/room/useRoomPlayerSync.ts:25` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `BOUNDARY_PAD` | const | `web/src/components/player/skin/fitInsidePlayer.ts:7` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `SkinGestureOptions` | interface | `web/src/components/player/skin/useSkinGestures.ts:10` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `SkinShortcutOptions` | interface | `web/src/components/player/skin/useSkinShortcuts.ts:29` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `VideoJsControls` | type | `web/src/components/player/video/useVideoJsControls.ts:174` | a | no reference in web/src, including tests | **Removed in SYNC-304** (was: remove) |
| `VideoSourceOptions` | interface | `web/src/components/player/video/useVideoSource.ts:15` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `LoadedSource` | interface | `web/src/components/player/video/video-source.ts:5` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `sourceFor` | function | `web/src/components/player/video/video-source.ts:12` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `proxyContentType` | function | `web/src/components/player/video/video-source.ts:22` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `YoutubeMediaBridgeDeps` | interface | `web/src/components/player/youtube/youtube-media-bridge.ts:11` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `YoutubeMediaBridge` | interface | `web/src/components/player/youtube/youtube-media-bridge.ts:24` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `YoutubeRendition` | interface | `web/src/components/player/youtube/youtube-media-lists.ts:10` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `YoutubeCaptionTrack` | class | `web/src/components/player/youtube/youtube-media-lists.ts:118` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `YoutubePlayer` | type | `web/src/components/player/youtube/youtube-media-state.ts:19` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `YoutubeMediaEvent` | type | `web/src/components/player/youtube/youtube-media-state.ts:172` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `availableRateOptions` | function | `web/src/components/player/youtube/youtube-media-state.ts:272` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `AMBIENT_SAMPLE_INTERVAL_MS` | const | `web/src/components/room/ambient-light.ts:11` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `AMBIENT_DARK_THRESHOLD` | const | `web/src/components/room/ambient-light.ts:14` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `SamplerState` | interface | `web/src/components/room/ambient-light.ts:16` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `brightestChannel` | function | `web/src/components/room/ambient-light.ts:75` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `PixelSource` | interface | `web/src/components/room/ambient-light.ts:95` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `PresenceActions` | interface | `web/src/components/room/presence-view.ts:6` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |

### Player modules (`web/src/player`)

| Item | Kind | File:line | Class | Evidence | Suggested action |
| --- | --- | --- | --- | --- | --- |
| `AdvanceCandidate` | interface | `web/src/player/advance.ts:8` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `AutoMenuKind` | type | `web/src/player/auto-tracks.ts:8` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `SplittableMenuEntry` | interface | `web/src/player/auto-tracks.ts:12` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `autoDubbedAudioLabels` | function | `web/src/player/auto-tracks.ts:30` | a | no reference in web/src, including tests | **Removed in SYNC-304** (was: remove) |
| `isAutoEntry` | function | `web/src/player/auto-tracks.ts:60` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `AutoplaySignal` | type | `web/src/player/autoplay-signal.ts:9` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `AutoplayEnv` | interface | `web/src/player/autoplay-signal.ts:11` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `WAIT_CAP_SEC` | const | `web/src/player/buffering-wait.ts:7` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `STALL_NOTICE_MS` | const | `web/src/player/buffering-wait.ts:9` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `joinNames` | function | `web/src/player/buffering-wait.ts:12` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `defaultCaptionTrack` | function | `web/src/player/caption-selection.ts:22` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `SeekSegment` | interface | `web/src/player/chapters.ts:16` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `CHAPTER_GAP_PX` | const | `web/src/player/chapters.ts:27` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `CURSOR_POINT_TTL_MS` | const | `web/src/player/cursor-point.ts:8` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `CURSOR_POINT_FADE_MS` | const | `web/src/player/cursor-point.ts:9` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `ItemMediaChoices` | interface | `web/src/player/media-choices.ts:43` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `PLAYBACK_RIGHTS` | const | `web/src/player/playback-rights.ts:7` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `PlaybackSyncState` | interface | `web/src/player/playback-sync.ts:3` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `DRIFT_THRESHOLD_SEC` | const | `web/src/player/playback-sync.ts:11` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `CATCH_UP_MAX_SEC` | const | `web/src/player/playback-sync.ts:14` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `CATCH_UP_BOOST` | const | `web/src/player/playback-sync.ts:15` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `CATCH_UP_MAX_FACTOR` | const | `web/src/player/playback-sync.ts:16` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `RATE_SCHEMA_MAX` | const | `web/src/player/playback-sync.ts:17` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `REMOTE_SEEK_STALE_MS` | const | `web/src/player/playback-sync.ts:21` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `playerDebugEnabled` | function | `web/src/player/playerLog.ts:30` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `observeRttMs` | function | `web/src/player/server-clock.ts:19` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `estimateOffsetMs` | function | `web/src/player/server-clock.ts:29` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `resetServerClock` | function | `web/src/player/server-clock.ts:72` | a | no reference in web/src, including tests | **Removed in SYNC-304** (was: remove) |
| `SponsorSkipView` | interface | `web/src/player/sponsorblock.ts:25` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `SPONSOR_CATEGORY_COLORS` | const | `web/src/player/sponsorblock.ts:63` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `formatClock` | function | `web/src/player/sponsorblock.ts:197` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `SubtitleStyle` | interface | `web/src/player/subtitle-style.ts:10` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `SUBTITLE_STYLE_KEY` | const | `web/src/player/subtitle-style.ts:23` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `DEFAULT_SUBTITLE_STYLE` | const | `web/src/player/subtitle-style.ts:25` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `parseSubtitleStyle` | function | `web/src/player/subtitle-style.ts:49` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `serializeSubtitleStyle` | function | `web/src/player/subtitle-style.ts:76` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `loadSubtitleStyle` | function | `web/src/player/subtitle-style.ts:100` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `saveSubtitleStyle` | function | `web/src/player/subtitle-style.ts:112` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `SyncDecision` | interface | `web/src/player/sync.ts:74` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `toRoomWait` | function | `web/src/player/sync.ts:119` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `toStallNotice` | function | `web/src/player/sync.ts:128` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `FilterableTrack` | interface | `web/src/player/track-filter.ts:4` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `TimedPiece` | interface | `web/src/player/vtt-words.ts:6` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `parseTime` | function | `web/src/player/vtt-words.ts:30` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `decodeEntities` | function | `web/src/player/vtt-words.ts:39` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `YTNamespace` | interface | `web/src/player/youtube-api.ts:37` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `PlayerClock` | interface | `web/src/player/youtube-api.ts:112` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `CaptionTrackInfo` | interface | `web/src/player/youtube-api.ts:165` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `CaptionSnapshot` | interface | `web/src/player/youtube-api.ts:170` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `QualityLevelInfo` | interface | `web/src/player/youtube-api.ts:226` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `QualitySnapshot` | interface | `web/src/player/youtube-api.ts:231` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `qualityLabelFor` | function | `web/src/player/youtube-api.ts:250` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `sortQualityIds` | function | `web/src/player/youtube-api.ts:272` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `isYouTubeUrl` | function | `web/src/player/youtube.ts:33` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `YouTubeSyncEvent` | type | `web/src/player/youtube.ts:74` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `isYouTubeBuffering` | function | `web/src/player/youtube.ts:86` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |

### Realtime (`web/src/realtime`)

| Item | Kind | File:line | Class | Evidence | Suggested action |
| --- | --- | --- | --- | --- | --- |
| `RoomJoinInput` | interface | `web/src/realtime/ws.ts:25` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `Unsubscribe` | type | `web/src/realtime/ws.ts:40` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |

### Stores and device preferences (`web/src/stores`)

| Item | Kind | File:line | Class | Evidence | Suggested action |
| --- | --- | --- | --- | --- | --- |
| `AuthMode` | type | `web/src/stores/auth-modal.ts:6` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `MOBILE_ROOM_LAYOUT_KEY` | const | `web/src/stores/device-prefs.ts:9` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `PLAYER_VOLUME_KEY` | const | `web/src/stores/device-prefs.ts:10` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `PLAYER_MUTED_KEY` | const | `web/src/stores/device-prefs.ts:11` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `AMBIENT_LIGHT_KEY` | const | `web/src/stores/device-prefs.ts:12` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `SUBTITLES_ENABLED_KEY` | const | `web/src/stores/device-prefs.ts:13` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `SUBTITLE_LANGUAGE_KEY` | const | `web/src/stores/device-prefs.ts:14` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `POINTER_ACTIVATION_KEY` | const | `web/src/stores/device-prefs.ts:15` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `POINTER_KEY_KEY` | const | `web/src/stores/device-prefs.ts:16` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `POINTER_SHARING_KEY` | const | `web/src/stores/device-prefs.ts:17` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `DEFAULT_MOBILE_ROOM_LAYOUT` | const | `web/src/stores/device-prefs.ts:23` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `parseMobileRoomLayout` | function | `web/src/stores/device-prefs.ts:26` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `DEFAULT_PLAYER_VOLUME` | const | `web/src/stores/device-prefs.ts:30` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `parsePlayerVolume` | function | `web/src/stores/device-prefs.ts:33` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `parsePlayerMuted` | function | `web/src/stores/device-prefs.ts:42` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `DEFAULT_AMBIENT_LIGHT` | const | `web/src/stores/device-prefs.ts:46` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `parseAmbientLight` | function | `web/src/stores/device-prefs.ts:49` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `SubtitleEnabled` | type | `web/src/stores/device-prefs.ts:55` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `parseSubtitleEnabled` | function | `web/src/stores/device-prefs.ts:60` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `parseSubtitleLanguage` | function | `web/src/stores/device-prefs.ts:65` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `DEFAULT_POINTER_ACTIVATION` | const | `web/src/stores/device-prefs.ts:81` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `DEFAULT_POINTER_KEY` | const | `web/src/stores/device-prefs.ts:82` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `parsePointerActivation` | function | `web/src/stores/device-prefs.ts:86` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `parsePointerKey` | function | `web/src/stores/device-prefs.ts:91` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `parsePointerSharing` | function | `web/src/stores/device-prefs.ts:97` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `ActiveSeekPreview` | interface | `web/src/stores/room-seek-preview.ts:7` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |

### Telemetry (`web/src/telemetry`)

| Item | Kind | File:line | Class | Evidence | Suggested action |
| --- | --- | --- | --- | --- | --- |
| `hashId` | function | `web/src/telemetry/events.ts:13` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `driftBucket` | function | `web/src/telemetry/events.ts:28` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `seekBucketSec` | function | `web/src/telemetry/events.ts:40` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `roundedTimeSec` | function | `web/src/telemetry/events.ts:45` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `RoomJoinOutcome` | type | `web/src/telemetry/events.ts:76` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `logDriftCorrection` | function | `web/src/telemetry/events.ts:144` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `logRemoteSeekApplied` | function | `web/src/telemetry/events.ts:159` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `SyncDecisionLike` | interface | `web/src/telemetry/events.ts:184` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `AuthFlow` | type | `web/src/telemetry/events.ts:280` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `isDebugTelemetry` | function | `web/src/telemetry/gate.ts:14` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `REDACTED` | const | `web/src/telemetry/redact.ts:15` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `isSensitiveKey` | function | `web/src/telemetry/redact.ts:26` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `redactAttributeValue` | function | `web/src/telemetry/redact.ts:54` | b | no production importer; only *.test.ts references it (internal use may exist) | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |

### Utils (`web/src/utils`)

| Item | Kind | File:line | Class | Evidence | Suggested action |
| --- | --- | --- | --- | --- | --- |
| `PartitionedRooms` | interface | `web/src/utils/myRooms.ts:6` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `StageItemState` | interface | `web/src/utils/stageWait.ts:3` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |
| `StageWait` | interface | `web/src/utils/stageWait.ts:9` | c | only same-file references; never imported | remove the `export` keyword (keep the definition) |

## Web — components, store state and actions

Every `.vue` file is referenced: each component name occurs in at least one other template or in `src/router/index.ts`; `App.vue` and all page components are routed or mounted. No component is orphaned. CSS: every class selector in `PlaylistPanel.css` and `RoomLayout.css` occurs in a template.

| Item | Kind | File:line | Class | Evidence | Suggested action |
| --- | --- | --- | --- | --- | --- |
| `useMyRoomsStore.reset` | store action | `web/src/stores/my-rooms.ts:45` | a | rg web/src: no .reset() call and no destructuring; only the store's return object names it | **Removed in SYNC-304** (was: remove) |
| `usePlaylist.addLocalFile` | composable method | `web/src/composables/usePlaylist.ts:211` | a | rg web/src: no caller outside the definition; useLocalShare uses addPlaylistLocal directly | **Not removed** — Not removed: now used by `usePlaylist.test.ts`, so it is no longer unused. |
| `usePlaylist.renameItem` | composable method | `web/src/composables/usePlaylist.ts:255` | a | rg web/src: no caller; PlaylistRowActions has no rename action | **Removed in SYNC-304** (was: remove) |
| `usePlaylist.dispose` | composable method | `web/src/composables/usePlaylist.ts:126` | c | registered on onUnmounted inside the composable; the returned member is never called | stop returning/exposing it |
| `useRoomFeed.presenceCount / presenceLines` | composable state | `web/src/composables/useRoomFeed.ts:119` | c | returned from useRoomFeed; Room.vue destructures neither and rg finds no other reader | stop returning/exposing it |
| `useRoomSecurity.youtubeIframe` | composable state | `web/src/composables/useRoomSecurity.ts:284` | c | returned but no consumer; Room.vue gets youtubeIframe from useRoomFeed | stop returning/exposing it |
| `useRoomSecurity.dispose` | composable method | `web/src/composables/useRoomSecurity.ts:296` | c | called by onUnmounted inside the composable; never called through the controller | stop returning/exposing it |
| `useLocalShare.lastSharedId` | composable state | `web/src/composables/useLocalShare.ts:80` | a | write-only ref (set at line 294); never read internally or externally | **Removed in SYNC-304** (was: remove) |
| `useLocalShare.shareFile` | composable method | `web/src/composables/useLocalShare.ts:249` | c | used only by pickAndShare in the same file; exported in the return object | stop returning/exposing it |
| `useLocalShare.refreshRestore` | composable method | `web/src/composables/useLocalShare.ts:98` | c | called only internally at line 242; exported in the return object | stop returning/exposing it |
| `room store: activeRoomId, snapshotItems, presenceEntries, participantInfo, fallbackItems, viewerCapability, sponsorSettings, youtubeIframeOverride` | store state | `web/src/stores/room.ts:331` | c | returned at lines 331-358 but read only inside stores/room.ts; useRoomFeed/useRoomShell expose the subset the pages consume | stop returning/exposing it |

Additional component-level dead declarations:

| Item | Kind | File:line | Class | Evidence | Suggested action |
| --- | --- | --- | --- | --- | --- |
| `airplaySupported` | computed state | `web/src/components/player/skin/SkinTopControls.vue:25` | a | set on mount at lines 87-91 and never read; no AirPlay button is rendered | **Not removed** — Kept: AirPlay backlog item. |
| `airplay-enter` / `airplay-exit` icons | constant entries | `web/src/components/player/skin/SkinIcon.ts:32` | a | registered in the icon map but no component renders either key | **Not removed** — Kept: AirPlay backlog item. |

## Web — WebSocket coverage versus the schema

Client message types come from `crates/schema/src/ws/client` (`serde(rename)` values plus the media constants). Handlers are the `socket.on('...')` calls under `web/src`.

| Message | Direction | Gap |
| --- | --- | --- |
| `room:delete` | sender | client schema has it; no web socket.send and no REST equivalent in web/src |
| `playlist:select` | sender | intentionally unsupported (server replies selection_locked); the client also never sends it |
| `local-media:webrtc:signal` | sender | no web sender and no handler; P2P signalling is unimplemented on the client |
| `local-media:ready (server frame)` | handler | no socket.on('local-media:ready'); only the client->server ready is sent |
| `local-media:webrtc:signal (server frame)` | handler | no socket.on; see above |
| `room:renamed (server frame)` | schema | web handles room:renamed but crates/schema ServerMessage has no such variant (findings #36) |

Correction to findings.md: `viewer:remint` **is** sent by `web/src/composables/useLocalSourceRetry.ts:57`, so it should not be in the "never sent" list.

## Unwired functionality

The tables above treat every row as removable. Some rows are not leftovers: they are features that were built and tested but never connected to production, so the behaviour they describe does not happen. Each row below was traced from the entry point to the unused piece.

### Defects (behaviour the code claims, missing in production)

| Feature | Built pieces | What is missing | Effect | Task |
| --- | --- | --- | --- | --- |
| Client IP behind a reverse proxy | `ClientIpExtractor::with_trusted_proxies` and `forwarded_client_ip` (`crates/ratelimit/src/keys.rs`) | Resolved by SYNC-296: `[api] trusted_proxies` (`API__TRUSTED_PROXIES`) feeds `ClientIpExtractor::resolve`, shared by the governor layers, the login throttle and the local-media gate. Before the fix, no config option existed and every layer read the socket peer. | `docker-compose.yml` publishes the port on `127.0.0.1` only, so a reverse proxy fronts the app and every request has the proxy's address. Per-IP HTTP limits become one global bucket; 10 failed logins from anyone in the window (`LOGIN_MAX_FAILS_PER_IP`) lock local login for everyone; viewer capabilities are all bound to the proxy address, so the IP binding checks nothing (relevant to SYNC-261). | SYNC-296 |
| YouTube caption enrichment | `REALTIME__YOUTUBE_CAPTION_ENRICH` flag (parsed and logged in `src/config`), `spawn_caption_enrichment` / `enrich_captions` | Nothing reads `realtime.youtube_caption_enrich` except the startup log line. | Setting the flag has no effect; native-provider items never get caption tracks from enrichment. | SYNC-298 |

### Decisions (built, never connected; wire or remove)

| Feature | Built pieces | What is missing |
| --- | --- | --- |
| Ownership succession | `record_ownership_transfer` (the reason-carrying log helper), the `ownership.transferred` action-log label in web | Wired by SYNC-299: the owner's departure queues the room in `room:pending-prunes` (60 s grace, or at once when the owner account is gone), and the prune pass moves ownership to `prune_successor` and logs `ownership.transferred`. The prune entry has no `reason` field, and `record_ownership_transfer` has no production caller. Ownership transfer still has no UI. |
| Player write-backs | Server handlers for `playlist:item:error`, `playlist:item:duration`, `playlist:item:title` (`crates/realtime/src/playlist/player_writeback.rs`) | The web client never sends them. An item that fails in every browser is never marked failed by a player; durations come only from the server's ffprobe, so items it cannot probe stay without a duration, and `ended` from a guest is then refused. |
| P2P local media | `local-media:webrtc:signal` forwarding, its rate bucket and schema (`SignalType::Ice`/`Hangup`) | No `RTCPeerConnection` in web; local shares always go through the WS relay. |
| yt-dlp single-flight lock and negative cache | `with_extract_lock`, `HeartbeatGuard`, `fetch_with_neg_cache`, `media:ytdlp:neg:*`, `ResolveLease::begin`/`finish` | Production resolves use only the per-item lease in `first_play`. The same URL can be extracted concurrently by several rooms or items, and a failing URL is re-extracted on every retry. The lease heartbeat is SYNC-287. |
| AirPlay button | `airplaySupported` probe, `airplay-enter`/`airplay-exit` icons (`SkinTopControls.vue`, `SkinIcon.ts`) | No button is rendered. |
| Narrow settings menu | `SkinControlBar.vue:128` passes `tiny`; `SkinSettingsMenu` declares `compact`/`tiny` | `tiny` only hides the whole settings trigger and popover (`v-if="!tiny"`, below 240 px); there is no tiny layout. `compact` has a layout (`settingsMenuLayout.ts`). |

### Checked and not unwired

These looked like features but are duplicates of a live path, so removing them loses nothing:

- `apply_duration_result` duplicates `stamp_duration`, which `run_duration_job` uses.
- `load_preview` / `caller_may_use` duplicate `load_import_preview` / `authorize_import`, which REST import uses; the preview room and caller check is enforced.
- `LiveRoomsRepo::rename_record` duplicates `move_live_keys`, which `rename_room` runs.
- `release_slug` / `release_room_slug` duplicate `remove_room_data`, which removes the `room:index` member.
- `usePlaylist.renameItem` lost its UI on purpose (`dc4aabc`, "no rename"); the REST rename route stays.
- `useMyRoomsStore.reset`: logout already invalidates the session queries.
- `autoDubbedAudioLabels`: the menu reads the same set through `useAutoDubbedAudioLabels`.
- `subtitle-style.ts`: the module is used by the subtitle dialog and overlay; only some of its exports are test-only.

## Summary

| Area | Class a (unused anywhere) | Class b (tests only) | Class c (unused-code-only / internal-only) |
| --- | --- | --- | --- |
| Rust | 28 | 64 | 9 |
| Web exported symbols | 17 | 62 | 141 |
| **Total** | **45** | **126** | **150** |

Separate from the class counts: 9 Valkey key rows (11 key patterns) have no production writer/reader, 5 SQL columns are never read, and 10 WebSocket message types/handlers are missing on one side. No Cargo feature is unused.

## Uncertain items

- `AllowListError::Empty`: confirmed never constructed, but it is part of the public error enum and the guard deliberately skips empty entries; removing it changes the public error surface.
- **Removed in SYNC-294.** `ServerMessage::LocalMediaReadyReply`: the variant is constructed only by the test-only `local_media_ready_reply` constructor, so the variant may be production-dead even though the enum variant itself is matched in serialization code.
- `SignalType::Ice` / `SignalType::Hangup`: no Rust construction outside tests, but they are wire enums deserialized from client/server JSON; they are live as schema, not dead code.
- `AdminRoomsResponse` and `MyRoomsResponse`: no Rust construction site, but `@return` doc annotations name them and oas-forge scans those annotations into `src/docs/openapi.yaml`; they are live for API generation.
- `THUMBNAIL_WIDTH`: ripgrep of stripped code shows no reference, but `format!("scale={THUMBNAIL_WIDTH}:-1")` uses inline capture at `crates/media/src/thumbnail/mod.rs:215`; it is live.
- `opt_string_lenient`, `opt_finite_lenient`, `opt_opt_string`, `opt_bool_lenient`: appear unused to identifier analysis but are named by `#[serde(deserialize_with = "...")]`; live.
- `PLAYLIST_MESSAGE_TYPES`: dead today, but it looks intended as the single list for router registration; a reviewer may prefer wiring it up over deleting it.
- `Store::release_room_slug` / `LiveRoomsRepo::release_slug`: classified c, not a, because a production-shaped call chain exists; only the top of the chain is test-referenced. If the delete path is meant to free the slug through these functions, the fix is to call `release_slug` from `delete_room` instead of deleting them.
- Web class (c) export rows are mostly type aliases and option interfaces used only inside their module. Removing the `export` keyword is safe, but some may be intentional API documentation; they are not dead code.
- The 10 barrel-only API types are exported from `web/src/api/index.ts` but never imported. They may be kept for external consumers of the web package; the package is private, so the inventory treats them as dead.
- `presenceCount` / `presenceLines` are returned by `useRoomFeed` but unused; they may be intended for a future presence badge.

## Stale findings corrected

- `viewer:remint` is sent (`web/src/composables/useLocalSourceRetry.ts:57`), contrary to findings.md line 28.
- `Store::release_room_slug` does have a caller chain through `LiveRoomsRepo::release_slug` and `realtime::room::lifecycle::slugs::release_slug`; the chain is test-only, which is why it is class c rather than absent.
- `account_keys` still calls the `user`, `user_name` and `user_identities` builders, so those builders are not dead code even though SQL ignores the Valkey keys; the keys themselves have no Valkey writer.

