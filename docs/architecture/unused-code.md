# Unused code inventory

Verified inventory of code with no production consumer, grouped by crate and web area. It extends the "Unused code" section of [findings.md](findings.md) and the per-area pages under `docs/architecture/`.

Method: every `pub`/`pub(crate)` item in `crates/*/src`, `src/`, `tests/` and `benches/` was extracted and each name was searched with ripgrep over the workspace (excluding `target/`, `.git/`, `web/node_modules/`, generated web code). References were classified as production code, test/bench code, import/re-export, comment, or string. Class (a) means no reference anywhere; (b) means referenced only by tests, benches or test helpers; (c) means referenced only from other unused code (web: the export is used only inside its defining module). Items that oas-forge consumes from doc comments, serde consumes from string attributes, or `format!` captures were treated as live and are listed under Uncertain.

Re-verified on `master b43a6079` after the typing refactor (typed REST bodies, typed action-log details, typed WS outbound fan-out, SeaORM entity conversions, generated web types): every remaining row was checked again with ripgrep. File:line values are current. Rows whose item was removed, or now has a production caller, were dropped. Classes were recomputed from the current reference counts. Web rows were checked against `web/src` and `web/e2e` (generated code excluded; barrel re-exports count as no use).

## Rust — class (a): no reference anywhere

| Item | Kind | File:line | Class | Evidence | Suggested action |
| --- | --- | --- | --- | --- | --- |
| `with_extract_lock` | function | crates/media/src/ytdlp/lock.rs:119 | a | only a re-export at `ytdlp/mod.rs:46` and a doc reference at `lock.rs:72`; live resolves take the per-item lease `media:ytdlp:resolve-lease:{room}:{item}` in `resolve/first_play.rs:108` instead | remove, or wire into the extractor |
| `PLAYLIST_MESSAGE_TYPES` | const | crates/realtime/src/playlist/cmd.rs:76 | a | only its definition; the five types are registered by literal in the router's `HandlerId::for_message_type` (`dispatch/router/mod.rs:75`) and parsed through `schema::ws::ClientMessage` | wire it into the router, or remove |
| `ResolveLease::begin` | method | crates/media/src/ytdlp/lease.rs:69 | a | no caller anywhere; only a doc link at `lease.rs:32`, and tests call `begin_with` | remove |
| `DURATION_SECONDS_EXTRA` | const | crates/realtime/src/resolve/duration.rs:36 | a | only its definition; the record carries the typed `PlaylistItem::duration_seconds` (serde key `durationSeconds`) read by `known_duration_ms`, and the literal appears only in `m20261126_000001_room_columns.rs:719` and tests | remove, or use it where the literal survives |

## Rust — class (b): referenced only by tests, benches or test helpers

| Item | Kind | File:line | Class | Evidence | Suggested action |
| --- | --- | --- | --- | --- | --- |
| `fake` | function | crates/api/src/routes/health.rs:122 | b | public test constructor in production code; only tests use it (`tests/health.rs:49`, `tests/ws_join.rs:54`) | keep if part of the tested public/test-helper surface, otherwise remove |
| `session_uid` | function | crates/auth/src/admin/mod.rs:284 | b | no production reference; tests at `tests/me_router.rs:126` | keep if part of the tested public/test-helper surface, otherwise remove |
| `test_session` | function | crates/auth/src/session/mod.rs:28 | b | behind the auth `test-helpers` feature; tests only (`tests/oidc_edge.rs:28`) | keep if part of the tested public/test-helper surface, otherwise remove |
| `assert_public_http_url` | function | crates/egress/src/guard.rs:294 | b | no production reference; tests at `crates/egress/tests/unit/tests.rs:39` | keep if part of the tested public/test-helper surface, otherwise remove |
| `assert_public_http_url_resolved` | function | crates/egress/src/guard.rs:335 | b | no production reference; tests at `crates/egress/tests/unit/tests.rs:41` | keep if part of the tested public/test-helper surface, otherwise remove |
| `ffprobe_available` | function | crates/media/src/ffprobe.rs:75 | b | no production reference; tests at `crates/media/tests/unit/ffprobe/tests.rs:12` | keep if part of the tested public/test-helper surface, otherwise remove |
| `pending_count` | function | crates/media/src/local/relay.rs:122 | b | no production reference; tests at `tests/local_range/provider.rs:39` | keep if part of the tested public/test-helper surface, otherwise remove |
| `owner_of` | function | crates/media/src/local/relay.rs:220 | b | no production reference; tests at `crates/media/tests/unit/local/relay.rs:44` | keep if part of the tested public/test-helper surface, otherwise remove |
| `with_ttl` | function | crates/media/src/proxy/hls.rs:75 | b | no production reference; tests at `crates/media/tests/unit/proxy/tests/hls.rs:271` | keep if part of the tested public/test-helper surface, otherwise remove |
| `ytdlp_format_args` | function | crates/media/src/resolve/ladder.rs:44 | b | no production reference; tests at `crates/media/tests/unit/resolve/tests/args_tests.rs:6` | keep if part of the tested public/test-helper surface, otherwise remove |
| `parse_master_playlist` | function | crates/media/src/resolve/paired_hls.rs:208 | b | no production reference; tests at `crates/media/tests/unit/resolve/paired_hls.rs:72` | keep if part of the tested public/test-helper surface, otherwise remove |
| `ffmpeg_available` | function | crates/media/src/thumbnail/mod.rs:63 | b | no production reference; tests at `crates/media/tests/unit/thumbnail/tests.rs:11` | keep if part of the tested public/test-helper surface, otherwise remove |
| `upstream_client` | function | crates/media/src/upstream.rs:74 | b | no production reference; tests at `crates/media/tests/unit/upstream.rs:9` | keep if part of the tested public/test-helper surface, otherwise remove |
| `fetch_with_neg_cache` | function | crates/media/src/ytdlp/neg_cache.rs:39 | b | re-exported by `ytdlp/mod.rs`; only tests call it (`tests/ytdlp_backend.rs:27`) | remove with the negative-cache feature, or wire it into the live extractor |
| `keyed_limit` | function | crates/ratelimit/src/http.rs:64 | b | no production reference; tests at `crates/ratelimit/tests/unit/http.rs:87` | keep if part of the tested public/test-helper surface, otherwise remove |
| `sub_count` | function | crates/realtime/src/hub/room_cache.rs:48 | b | no production reference; tests at `crates/realtime/tests/unit/hub/ticker.rs:142` | keep if part of the tested public/test-helper surface, otherwise remove |
| `member_count` | function | crates/realtime/src/hub/rooms.rs:92 | b | no production reference; tests at `crates/realtime/tests/unit/hub/rooms.rs:12` | keep if part of the tested public/test-helper surface, otherwise remove |
| `set_join_password` | function | crates/realtime/src/identity/argon.rs:93 | b | no production reference; tests at `crates/realtime/tests/unit/dispatch/store_join/live_tests.rs:6` | keep if part of the tested public/test-helper surface, otherwise remove |
| `generate_secret` | function | crates/realtime/src/identity/mod.rs:44 | b | no production reference; tests at `crates/realtime/tests/unit/identity/tests.rs:10` | keep if part of the tested public/test-helper surface, otherwise remove |
| `verify_identity` | function | crates/realtime/src/identity/mod.rs:105 | b | no production reference; tests at `crates/realtime/tests/unit/identity/tests.rs:55` | keep if part of the tested public/test-helper surface, otherwise remove |
| `preview_not_found_event` | function | crates/realtime/src/playlist/import.rs:114 | b | no production reference; tests at `tests/playlist_import.rs:28` | keep if part of the tested public/test-helper surface, otherwise remove |
| `invalid_payload_event` | function | crates/realtime/src/playlist/import.rs:120 | b | no production reference; tests at `tests/playlist_import.rs:27` | keep if part of the tested public/test-helper surface, otherwise remove |
| `should_spawn_reclaim` | function | crates/realtime/src/resolve/reclaim.rs:33 | b | production mentions it only in a doc comment (`reclaim.rs:12`); tests at `crates/realtime/tests/unit/resolve/reclaim.rs:272` | keep if part of the tested public/test-helper surface, otherwise remove |
| `record_ownership_transfer` | function | crates/realtime/src/room/actionlog.rs:114 | b | no production reference; tests at `crates/realtime/tests/unit/room/actionlog.rs:92`. The prune path logs through `transfer_ownership_on_prune` (SYNC-299), so this helper has no reason-carrying caller | keep if part of the tested public/test-helper surface, otherwise remove |
| `DEFAULT_SWEEP_INTERVAL_SECS` | const | crates/realtime/src/room/lifecycle/sweep.rs:37 | b | no production reference; tests at `tests/realtime_sweep.rs:15` | keep if part of the tested public/test-helper surface, otherwise remove |
| `apply_seek` | function | crates/realtime/src/room/playback/mod.rs:178 | b | no production reference; tests at `crates/realtime/tests/unit/room/playback/wait_tests.rs:10` | remove with its tests, or wire it |
| `LoginRequest` | type | crates/schema/src/http/account.rs:22 | b | no production reference; tests at `tests/admin_users/patch_tests.rs:74` | keep if part of the tested public/test-helper surface, otherwise remove |
| `decode_command` | function | crates/schema/src/shared/playback/command.rs:263 | b | no production reference; tests at `tests/playback_cmds.rs:32` | keep if part of the tested public/test-helper surface, otherwise remove |
| `decode_playlist_command` | function | crates/schema/src/shared/playlist/command.rs:167 | b | no production reference; tests at `tests/realtime_first_play.rs:30` | keep if part of the tested public/test-helper surface, otherwise remove |
| `run_storage_contract` | function | crates/store/src/contract.rs:81 | b | no production reference; tests at `crates/store/tests/unit/sql/tests.rs:16` (test support API) | keep if part of the tested public/test-helper surface, otherwise remove |
| `slug_indexed` | function | crates/store/src/repos/live/slug.rs:100 | b | no production reference; tests at `tests/room_indexes.rs:177` | keep if part of the tested public/test-helper surface, otherwise remove |
| `viewer_get` | function | crates/store/src/repos/media.rs:87 | b | no production reference; tests at `tests/valkey_scripts/session_tests.rs:54` | keep if part of the tested public/test-helper surface, otherwise remove |
| `connect_sql_only` | function | crates/store/src/sql/mod.rs:135 | b | no production reference; called through `crates/store/src/test_helpers.rs:123` (test support API) | keep if part of the tested public/test-helper surface, otherwise remove |
| `client_msg` | function | crates/store/src/valkey/conn/mod.rs:62 | b | no production reference; tests at `tests/store_timeouts.rs:47` (test support API) | keep if part of the tested public/test-helper surface, otherwise remove |
| `with_key_prefix` | function | crates/store/src/valkey/conn/mod.rs:138 | b | no production reference; tests at `tests/store_timeouts.rs:90` (test support API) | keep if part of the tested public/test-helper surface, otherwise remove |
| `user_index` | function | crates/store/src/valkey/keys.rs:66 | b | no production reference; tests at `crates/store/tests/unit/valkey/keys.rs:11` | keep if part of the tested public/test-helper surface, otherwise remove |
| `user_oidc_index` | function | crates/store/src/valkey/keys.rs:91 | b | no production reference; tests at `crates/store/tests/unit/valkey/keys.rs:18` | keep if part of the tested public/test-helper surface, otherwise remove |
| `audit_admin` | function | crates/store/src/valkey/keys.rs:97 | b | no production reference; tests at `crates/store/tests/unit/valkey/keys.rs:21` | keep if part of the tested public/test-helper surface, otherwise remove |
| `app_alive` | function | crates/store/src/valkey/keys.rs:237 | b | no production reference; tests at `crates/store/tests/unit/valkey/keys.rs:68` | keep if part of the tested public/test-helper surface, otherwise remove |
| `with_socket_config` | function | crates/ws/src/lib.rs:87 | b | no production reference; tests at `tests/ws_transport.rs:77` | keep if part of the tested public/test-helper surface, otherwise remove |
| `ResolveLease` | struct | crates/media/src/ytdlp/lease.rs:22 | b | re-exported by `ytdlp/mod.rs`; only tests use `begin_with` (`tests/ytdlp_backend.rs:25`) | remove with the lease feature, or wire it into `first_play` |
| `ResolveLease::finish` | method | crates/media/src/ytdlp/lease.rs:81 | b | only tests call it (`tests/ytdlp_backend.rs:96`) | remove with the lease feature, or wire it |
| `PLAYLIST_PREVIEW_PER_MINUTE` | const | crates/ratelimit/src/http.rs:43 | b | no production reference; tests at `crates/ratelimit/tests/unit/http.rs:53` | keep if part of the tested public/test-helper surface, otherwise remove |
| `PLAYLIST_PREVIEW_BURST` | const | crates/ratelimit/src/http.rs:45 | b | no production reference; tests at `crates/ratelimit/tests/unit/http.rs:54` | keep if part of the tested public/test-helper surface, otherwise remove |
| `finalize_resolve` | function | crates/realtime/src/resolve/mint.rs:296 | b | no production reference; tests at `crates/realtime/tests/unit/resolve/mint/tests/mod.rs:128` | keep if part of the tested public/test-helper surface, otherwise remove |
| `OWNERSHIP_TRANSFERRED_ACTION` | const | crates/realtime/src/room/ownership.rs:16 | b | no production reference; tests at `crates/realtime/tests/unit/room/lifecycle/prune.rs:101` | keep if part of the tested public/test-helper surface, otherwise remove |
| `cas_state_as_holder_paused` | method | crates/store/src/repos/live/cas.rs:165 | b | no production reference; tests at `crates/store/tests/unit/room_lock.rs:315` | keep if part of the tested public/test-helper surface, otherwise remove |
| `migrate_steps` | function | crates/store/src/sql/mod.rs:234 | b | no production reference; tests at `crates/store/tests/unit/sql/migration/mod.rs:29` | keep if part of the tested public/test-helper surface, otherwise remove |

## Rust — class (c): referenced only from other unused code

| Item | Kind | File:line | Class | Evidence | Suggested action |
| --- | --- | --- | --- | --- | --- |
| `MediaCacheRepo::read_failure` | method | crates/store/src/repos/media.rs:149 | c | only test-only `fetch_with_neg_cache` (`crates/media/src/ytdlp/neg_cache.rs:51`) and tests call it | remove with the negative-cache feature |
| `MediaCacheRepo::write_failure` | method | crates/store/src/repos/media.rs:153 | c | only test-only `fetch_with_neg_cache` (`crates/media/src/ytdlp/neg_cache.rs:62`) and tests call it | remove with the negative-cache feature |
| `HeartbeatGuard` | struct | crates/media/src/ytdlp/heartbeat.rs:13 | c | used by the test-only `ResolveLease` and `with_extract_lock_impl`; tests also start it directly | remove with the single-flight lock and lease, or wire them |
| `with_extract_lock_impl` | function | crates/media/src/ytdlp/lock.rs:78 | c | only `with_extract_lock` (re-export only) and tests call it | remove with the single-flight lock, or wire it |
| `ytdlp_neg` | key builder | crates/store/src/valkey/keys.rs:164 | c | only `MediaCacheRepo::read_failure`/`write_failure` use it; those are reached only from test-only `fetch_with_neg_cache` | remove with the negative-cache feature, or wire it into the live extractor |
| `PlaybackOp::from_message_type` | method | crates/schema/src/shared/playback/command.rs:56 | c | only `decode_command` (test-only) and tests call it | remove with `decode_command`, or wire it |
| `run_concurrent_renames` | function | crates/store/src/contract.rs:77 | c | only test-only `run_storage_contract` (`contract.rs:93`) and `crates/store/tests/unit/sql/tests.rs:154` call it | keep with the test contract, or remove |

## Valkey keys without a production writer or reader

Key builders live in `crates/store/src/valkey/keys.rs`; the table was rebuilt from call sites, not copied from the docs.

| Key | Builder | File:line | Missing side | Evidence | Suggested action |
| --- | --- | --- | --- | --- | --- |
| `user:index` | `user_index` | `crates/store/src/valkey/keys.rs:66` | writer and reader | rg: only `crates/store/tests/unit/valkey/keys.rs:11` references the builder | remove builder |
| `user:{uid}:oidc` | `user_oidc_index` | `crates/store/src/valkey/keys.rs:91` | writer and reader | rg: only the keys unit test (`:18`) references it | remove builder |
| `audit:admin` | `audit_admin` | `crates/store/src/valkey/keys.rs:97` | writer and reader | rg: only the keys unit test (`:21`); AuditRepo writes/reads SQL `audits` | remove builder |
| `rate:{key}` | `rate_limit` | `crates/store/src/valkey/keys.rs:231` | writer and reader | only the keys unit test (`:67`) references the builder | remove builder |
| `app:alive` | `app_alive` | `crates/store/src/valkey/keys.rs:237` | writer and reader | no `keys::app_alive` call site anywhere; only the keys unit test (`:68`) | remove builder |
| `room:{id}:presence` | `room_presence` | `crates/store/src/valkey/keys.rs:39` | writer and reader | only the delete garbage list names it (`crates/realtime/src/room/lifecycle/delete/mod.rs:189`); presence is in the room JSON | remove builder and the delete-list entry |
| `media:ytdlp:neg:{hash}` | `ytdlp_neg` | `crates/store/src/valkey/keys.rs:164` | production writer and reader | only `MediaCacheRepo::read_failure`/`write_failure`, reached only through test-only `fetch_with_neg_cache` | remove with the negative-cache feature or wire it into the live extractor |
| `user:{uid}`, `user:{uid}:identities` | `user`, `user_identities` | `crates/store/src/valkey/keys.rs:57` | Valkey writer and reader | no production caller: accounts are SQL rows and the claim uses `username_lower`; only the keys unit test and one session test (`crates/api/tests/unit/session.rs:19`) reference the builders | remove the builders, or keep them only if the legacy Valkey layout is still supported |

## SQL columns never read

Every column of the SQL schema has a reader or a writer that matters, so the
table this section held is retired. The room columns are read by
`sql/room_rows.rs::record_from_rows`, which now assembles the record from the
entity conversions (`room::Model::record_parts`, `playlist_item::Model::into_item`,
`playlist_chapter::Model::into_chapter`, `playlist_segment::Model::into_segment`,
`room_role::Model::into_pair`), or by a query predicate (`owner_id` and
`owner_kind` by `list_owned_rooms`, `empty_since` by `sweep_candidates`,
`revision` by the commit fence in `update_room`). `created_at` and `updated_at`
of `rooms` are read by the admin room list (`createdAt`, `updatedAt`).
`identities.created_at` is read by `load_identity_links` for the admin user
list, and the `accounts` columns by `From<Model> for StoredAccount`.

## Cargo features

No feature is defined without being enabled. Every `test-helpers` feature is enabled by a dev-dependency or by the root test dependencies: root `[dev-dependencies]` enables store/media/ws/realtime/api/auth, `crates/ws` enables realtime, `crates/realtime` enables store, `crates/media` enables store, and `crates/store` enables itself for its external unit test target. `crates/auth`'s optional `axum`/`base64`/`hmac`/`sha2` are pulled only through its `test-helpers` feature and are used by the FakeIdp. `crates/schema`'s optional `sea-orm` feature is enabled by `crates/store`.

## Web — exported symbols never imported

Evidence for every row: the declaration is exported, but no file under `web/src` (generated code excluded) imports or otherwise consumes it. Class (a) has no reference even in tests; (b) is referenced only by `*.test.ts`; (c) is used only inside its defining module, so the export is unnecessary. Each declaration was checked with ripgrep over `web/src` and `web/e2e`; barrel re-exports count as no use.

### API layer (`web/src/api`)

| Item | Kind | File:line | Class | Evidence | Suggested action |
| --- | --- | --- | --- | --- | --- |
| `PROBLEM_TYPE_PREFIX` | const | web/src/api/http/problem.ts:7 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `ProblemError` | class | web/src/api/http/problem.ts:41 | c | same-file references (`problemFrom`, `problemText`) and a type-only barrel re-export; no importer | remove the `export` keyword and the barrel re-export (keep the definition) |
| `MyRoomCurrentItem` | interface | web/src/api/http/rooms.ts:35 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `SiteRole` | type | web/src/api/types.ts:5 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `PlaybackMode` | type | web/src/api/types.ts:7 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `RoomSummary` | interface | web/src/api/types.ts:40 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `AdminIdentityLink` | interface | web/src/api/types.ts:60 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `DeleteAccountInput` | interface | web/src/api/http/account.ts:151 | c | same-file parameter type (`account.ts:156`) and a barrel re-export; no importer | remove the `export` keyword and the barrel re-export (keep the definition) |
| `AuthApiUser` | interface | web/src/api/http/auth.ts:25 | c | same-file return types and barrel re-exports; no importer | remove the `export` keyword and the barrel re-exports (keep the definition) |
| `isAuthUser` | function | web/src/api/http/auth.ts:219 | c | same-file production calls (`auth.ts:98`, `:149`) and a barrel re-export; no importer | remove the `export` keyword and the barrel re-export |
| `MediaCheckSuccess` | interface | web/src/api/http/media.ts:17 | c | same-file union member and a barrel re-export; no importer | remove the `export` keyword and the barrel re-export (keep the definition) |
| `MediaCheckFailure` | interface | web/src/api/http/media.ts:30 | c | same-file union member and a barrel re-export; no importer | remove the `export` keyword and the barrel re-export (keep the definition) |
| `MediaCheckApiResponse` | type | web/src/api/http/media.ts:38 | c | barrel re-exports only (`api/index.ts`, `api/http/index.ts`); no importer | remove the `export` keyword and the barrel re-exports (keep the definition) |

### Composables (`web/src/composables`)

| Item | Kind | File:line | Class | Evidence | Suggested action |
| --- | --- | --- | --- | --- | --- |
| `formatPosition` | function | web/src/composables/actionLogLabel.ts:8 | b | exported and used inside the module; only `actionLogLabel.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `humanizeCode` | function | web/src/composables/actionLogLabel.ts:24 | b | exported and used inside the module; only `actionLogLabel.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `ActionPayloadMap` | interface | web/src/composables/actionLogParse.ts:28 | b | exported and used inside the module; only `actionLogLabel.test.ts` imports it | keep if the typed action map is deliberately tested; otherwise stop exporting |
| `KnownAction` | type | web/src/composables/actionLogParse.ts:53 | b | exported and used inside the module; only `actionLogLabel.test.ts` imports it | keep if the typed action map is deliberately tested; otherwise stop exporting |
| `UnknownActionLogEntry` | interface | web/src/composables/actionLogParse.ts:101 | b | exported and used inside the module; only `actionLogLabel.test.ts` imports it | keep if the typed action map is deliberately tested; otherwise stop exporting |
| `KnownActionLogEntry` | type | web/src/composables/actionLogParse.ts:92 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `ProbedMedia` | interface | web/src/composables/localMediaFiles.ts:187 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `probeLocalMedia` | function | web/src/composables/localMediaFiles.ts:194 | c | same-file production call (`localMediaFiles.ts:231`); no importer | remove the `export` keyword (keep the definition) |
| `FileInputOpen` | type | web/src/composables/localMediaFiles.ts:241 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `pickLocalMediaFiles` | function | web/src/composables/localMediaFiles.ts:265 | c | same-file production call (`localMediaFiles.ts:294`); no importer | remove the `export` keyword (keep the definition) |
| `thumbnailFor` | function | web/src/composables/playlistDrag.ts:12 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `ThumbnailItem` | interface | web/src/composables/playlistDrag.ts:20 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `PlaylistRow` | interface | web/src/composables/playlistDrag.ts:36 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `ImportableEntry` | interface | web/src/composables/playlistImport.ts:3 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `SHEET_CLOSE_FRACTION` | const | web/src/composables/useBottomSheet.ts:17 | b | exported and used inside the module; only `useBottomSheet.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `SHEET_FLICK_PX_PER_MS` | const | web/src/composables/useBottomSheet.ts:19 | b | exported and used inside the module; only `useBottomSheet.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `PILL_DRAG_PX` | const | web/src/composables/useBottomSheet.ts:21 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `SheetRelease` | interface | web/src/composables/useBottomSheet.ts:23 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `shouldCloseSheet` | function | web/src/composables/useBottomSheet.ts:33 | b | exported and used inside the module; only `useBottomSheet.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `shouldOpenSheet` | function | web/src/composables/useBottomSheet.ts:42 | b | exported and used inside the module; only `useBottomSheet.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `BottomSheetOptions` | interface | web/src/composables/useBottomSheet.ts:46 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `WAIT_TOAST_ID` | const | web/src/composables/useBufferingWaitToast.ts:11 | b | exported and used inside the module; only `useBufferingWaitToast.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `BufferingWaitToastOptions` | interface | web/src/composables/useBufferingWaitToast.ts:13 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `CONNECTION_TOAST_ID` | const | web/src/composables/useConnectionToast.ts:8 | b | exported and used inside the module; only `useConnectionToast.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `FIRST_CONNECT_NOTICE_MS` | const | web/src/composables/useConnectionToast.ts:10 | b | exported and used inside the module; only `useConnectionToast.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `ConnectionToastOptions` | interface | web/src/composables/useConnectionToast.ts:12 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `CursorPointerOptions` | interface | web/src/composables/useCursorPointer.ts:20 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `HashIdentity` | interface | web/src/composables/useHashIdentity.ts:7 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `LocalShareResult` | interface | web/src/composables/useLocalShare.ts:64 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `RestoreCandidate` | interface | web/src/composables/useLocalShare.ts:70 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `SourceRetryAction` | type | web/src/composables/useLocalSourceRetry.ts:9 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `decideSourceRetry` | function | web/src/composables/useLocalSourceRetry.ts:12 | b | exported and used inside the module; only `useLocalSourceRetry.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `PHONE_LANDSCAPE_QUERY` | const | web/src/composables/useMobileRoomLayout.ts:11 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `VolumeTarget` | interface | web/src/composables/usePlayerVolume.ts:11 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `PRESENCE_HEARTBEAT_MS` | const | web/src/composables/usePresenceReporter.ts:15 | b | exported and used inside the module; only `usePresenceReporter.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `PRESENCE_DRIFT_MS` | const | web/src/composables/usePresenceReporter.ts:17 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `IDLE_PRESENCE` | const | web/src/composables/usePresenceReporter.ts:21 | b | exported and used inside the module; only `usePresenceReporter.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `PresenceReporterOptions` | interface | web/src/composables/usePresenceReporter.ts:28 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `RoomFeedHandlers` | interface | web/src/composables/useRoomConnection.ts:24 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `RoomConnectionBindings` | interface | web/src/composables/useRoomConnection.ts:32 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `RoomConnectionOptions` | interface | web/src/composables/useRoomConnection.ts:42 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `describeRoomErrorToast` | function | web/src/composables/useRoomErrorToast.ts:21 | b | exported and used inside the module; only `useRoomErrorToast.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `RoomErrorToastOptions` | interface | web/src/composables/useRoomErrorToast.ts:51 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `PlaybackSendType` | type | web/src/composables/useRoomPlayback.ts:18 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `RoomSecurity` | interface | web/src/composables/useRoomSecurity.ts:29 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `defaultRoomSecurity` | const | web/src/composables/useRoomSecurity.ts:36 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `extractRoomSecurity` | function | web/src/composables/useRoomSecurity.ts:53 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `SponsorBlockPatchInput` | interface | web/src/composables/useRoomSecurity.ts:73 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `RoomSecurityOptions` | interface | web/src/composables/useRoomSecurity.ts:78 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `RoomShellElements` | interface | web/src/composables/useRoomShell.ts:14 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `SWIPE_THRESHOLD_PX` | const | web/src/composables/useRoomSidePanel.ts:13 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `RoomSidePanelOptions` | interface | web/src/composables/useRoomSidePanel.ts:15 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `PROGRESS_TOAST_ICON` | const | web/src/composables/useRoomToast.ts:11 | b | exported and used inside the module; only `useRoomToast.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `RoomToastAction` | interface | web/src/composables/useRoomToast.ts:14 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `RoomProgressToast` | interface | web/src/composables/useRoomToast.ts:19 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `RoomToastColor` | type | web/src/composables/useRoomToast.ts:25 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `SIDEBAR_STORAGE_KEY` | const | web/src/composables/useSidebarCollapsed.ts:6 | b | exported and used inside the module; only `useSidebarCollapsed.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `SidebarStoredState` | type | web/src/composables/useSidebarCollapsed.ts:8 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `serializeSidebarState` | function | web/src/composables/useSidebarCollapsed.ts:10 | b | exported and used inside the module; only `useSidebarCollapsed.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `resolveSidebarCollapsed` | function | web/src/composables/useSidebarCollapsed.ts:19 | b | exported and used inside the module; only `useSidebarCollapsed.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `SPONSOR_SKIPPING_TOAST_ID` | const | web/src/composables/useSponsorBlockToasts.ts:11 | b | exported and used inside the module; only `useSponsorBlockToasts.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `SPONSOR_SKIPPED_TOAST_ID` | const | web/src/composables/useSponsorBlockToasts.ts:12 | b | exported and used inside the module; only `useSponsorBlockToasts.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `SPONSOR_SKIPPED_TOAST_MS` | const | web/src/composables/useSponsorBlockToasts.ts:14 | b | exported and used inside the module; only `useSponsorBlockToasts.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `SponsorToastOptions` | interface | web/src/composables/useSponsorBlockToasts.ts:16 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `ViewerMediaPreferencesOptions` | interface | web/src/composables/useViewerMediaPreferences.ts:41 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |

### Components and component helpers (`web/src/components`)

| Item | Kind | File:line | Class | Evidence | Suggested action |
| --- | --- | --- | --- | --- | --- |
| `RoomPlayerMediaEventsOptions` | interface | web/src/components/player/room/useRoomPlayerMediaEvents.ts:12 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `RoomPlayerSyncOptions` | interface | web/src/components/player/room/useRoomPlayerSync.ts:25 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `BOUNDARY_PAD` | const | web/src/components/player/skin/fitInsidePlayer.ts:7 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `SETTINGS_MENU_COMPACT_CLASS` | const | web/src/components/player/skin/settingsMenuLayout.ts:4 | b | exported and used inside the module; only `settingsMenuLayout.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `SkinGestureOptions` | interface | web/src/components/player/skin/useSkinGestures.ts:10 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `SkinShortcutOptions` | interface | web/src/components/player/skin/useSkinShortcuts.ts:29 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `VideoSourceOptions` | interface | web/src/components/player/video/useVideoSource.ts:15 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `LoadedSource` | interface | web/src/components/player/video/video-source.ts:5 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `sourceFor` | function | web/src/components/player/video/video-source.ts:12 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `proxyContentType` | function | web/src/components/player/video/video-source.ts:22 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `YoutubeMediaBridgeDeps` | interface | web/src/components/player/youtube/youtube-media-bridge.ts:11 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `YoutubeMediaBridge` | interface | web/src/components/player/youtube/youtube-media-bridge.ts:24 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `YoutubeRendition` | interface | web/src/components/player/youtube/youtube-media-lists.ts:10 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `YoutubeCaptionTrack` | class | web/src/components/player/youtube/youtube-media-lists.ts:118 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `YoutubePlayer` | type | web/src/components/player/youtube/youtube-media-state.ts:19 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `YoutubeMediaEvent` | type | web/src/components/player/youtube/youtube-media-state.ts:172 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `availableRateOptions` | function | web/src/components/player/youtube/youtube-media-state.ts:272 | b | exported and used inside the module; only `youtube-media-state.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `AMBIENT_SAMPLE_INTERVAL_MS` | const | web/src/components/room/ambient-light.ts:11 | b | exported and used inside the module; only `ambient-light.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `AMBIENT_DARK_THRESHOLD` | const | web/src/components/room/ambient-light.ts:14 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `SamplerState` | interface | web/src/components/room/ambient-light.ts:16 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `brightestChannel` | function | web/src/components/room/ambient-light.ts:75 | b | exported and used inside the module; only `ambient-light.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `PixelSource` | interface | web/src/components/room/ambient-light.ts:95 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `PresenceActions` | interface | web/src/components/room/presence-view.ts:6 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |

### Player modules (`web/src/player`)

| Item | Kind | File:line | Class | Evidence | Suggested action |
| --- | --- | --- | --- | --- | --- |
| `AdvanceCandidate` | interface | web/src/player/advance.ts:8 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `AutoMenuKind` | type | web/src/player/auto-tracks.ts:8 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `SplittableMenuEntry` | interface | web/src/player/auto-tracks.ts:12 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `isAutoEntry` | function | web/src/player/auto-tracks.ts:56 | b | exported and used inside the module; only `auto-tracks.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `AutoplaySignal` | type | web/src/player/autoplay-signal.ts:9 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `AutoplayEnv` | interface | web/src/player/autoplay-signal.ts:11 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `WAIT_CAP_SEC` | const | web/src/player/buffering-wait.ts:7 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `STALL_NOTICE_MS` | const | web/src/player/buffering-wait.ts:9 | b | exported and used inside the module; only `buffering-wait.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `joinNames` | function | web/src/player/buffering-wait.ts:12 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `defaultCaptionTrack` | function | web/src/player/caption-selection.ts:22 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `SeekSegment` | interface | web/src/player/chapters.ts:16 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `CHAPTER_GAP_PX` | const | web/src/player/chapters.ts:27 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `CURSOR_POINT_TTL_MS` | const | web/src/player/cursor-point.ts:8 | b | exported and used inside the module; only `cursor-point.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `CURSOR_POINT_FADE_MS` | const | web/src/player/cursor-point.ts:9 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `ItemMediaChoices` | interface | web/src/player/media-choices.ts:43 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `PLAYBACK_RIGHTS` | const | web/src/player/playback-rights.ts:11 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `PLAYBACK_RATE_SENDER` | const | web/src/player/playback-rights.ts:12 | c | same-file provide/inject only; no importer | remove the `export` keyword (keep the definition) |
| `PlaybackSyncState` | interface | web/src/player/playback-sync.ts:3 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `DRIFT_THRESHOLD_SEC` | const | web/src/player/playback-sync.ts:11 | b | exported and used inside the module; only `playback-sync.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `CATCH_UP_MAX_SEC` | const | web/src/player/playback-sync.ts:14 | b | exported and used inside the module; only `playback-sync.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `CATCH_UP_BOOST` | const | web/src/player/playback-sync.ts:15 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `CATCH_UP_MAX_FACTOR` | const | web/src/player/playback-sync.ts:16 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `RATE_SCHEMA_MAX` | const | web/src/player/playback-sync.ts:17 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `REMOTE_SEEK_STALE_MS` | const | web/src/player/playback-sync.ts:21 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `playerDebugEnabled` | function | web/src/player/playerLog.ts:30 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `observeRttMs` | function | web/src/player/server-clock.ts:19 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `estimateOffsetMs` | function | web/src/player/server-clock.ts:29 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `SponsorSkipView` | interface | web/src/player/sponsorblock.ts:25 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `SPONSOR_CATEGORY_COLORS` | const | web/src/player/sponsorblock.ts:63 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `formatClock` | function | web/src/player/sponsorblock.ts:197 | b | exported and used inside the module; only `sponsorblock.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `SubtitleStyle` | interface | web/src/player/subtitle-style.ts:10 | b | exported and used inside the module; only `subtitle-style.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `SUBTITLE_STYLE_KEY` | const | web/src/player/subtitle-style.ts:23 | b | exported and used inside the module; only `subtitle-style.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `DEFAULT_SUBTITLE_STYLE` | const | web/src/player/subtitle-style.ts:25 | b | exported and used inside the module; only `subtitle-style.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `parseSubtitleStyle` | function | web/src/player/subtitle-style.ts:49 | b | exported and used inside the module; only `subtitle-style.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `serializeSubtitleStyle` | function | web/src/player/subtitle-style.ts:76 | b | exported and used inside the module; only `subtitle-style.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `loadSubtitleStyle` | function | web/src/player/subtitle-style.ts:100 | b | exported and used inside the module; only `subtitle-style.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `saveSubtitleStyle` | function | web/src/player/subtitle-style.ts:112 | b | exported and used inside the module; only `subtitle-style.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `SyncDecision` | interface | web/src/player/sync.ts:74 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `toRoomWait` | function | web/src/player/sync.ts:119 | b | exported and used inside the module; only `sync.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `toStallNotice` | function | web/src/player/sync.ts:128 | b | exported and used inside the module; only `sync.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `FilterableTrack` | interface | web/src/player/track-filter.ts:4 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `TimedPiece` | interface | web/src/player/vtt-words.ts:6 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `parseTime` | function | web/src/player/vtt-words.ts:30 | b | exported and used inside the module; only `vtt-words.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `decodeEntities` | function | web/src/player/vtt-words.ts:39 | b | exported and used inside the module; only `vtt-words.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `YTNamespace` | interface | web/src/player/youtube-api.ts:38 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `PlayerClock` | interface | web/src/player/youtube-api.ts:123 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `CaptionTrackInfo` | interface | web/src/player/youtube-api.ts:176 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `CaptionSnapshot` | interface | web/src/player/youtube-api.ts:181 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `QualityLevelInfo` | interface | web/src/player/youtube-api.ts:237 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `QualitySnapshot` | interface | web/src/player/youtube-api.ts:242 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `qualityLabelFor` | function | web/src/player/youtube-api.ts:261 | b | exported and used inside the module; only `youtube-quality.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `sortQualityIds` | function | web/src/player/youtube-api.ts:283 | b | exported and used inside the module; only `youtube-quality.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `isYouTubeUrl` | function | web/src/player/youtube.ts:33 | b | exported and used inside the module; only `youtube.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `YouTubeSyncEvent` | type | web/src/player/youtube.ts:74 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `isYouTubeBuffering` | function | web/src/player/youtube.ts:86 | b | exported and used inside the module; only `youtube.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `OncePerItem` | interface | web/src/player/item-reports.ts:71 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `hasKnownDuration` | function | web/src/player/item-reports.ts:21 | b | exported and used inside the module; only `item-reports.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `ROOM_RATE_MIN` | const | web/src/player/room-speed.ts:4 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `ROOM_RATE_MAX` | const | web/src/player/room-speed.ts:5 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `clampRoomRate` | function | web/src/player/room-speed.ts:7 | b | exported and used inside the module; only `room-speed.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |

### Realtime (`web/src/realtime`)

| Item | Kind | File:line | Class | Evidence | Suggested action |
| --- | --- | --- | --- | --- | --- |
| `RoomJoinInput` | interface | web/src/realtime/ws.ts:25 | b | exported and used inside the module; only `roomJoinInput.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `Unsubscribe` | type | web/src/realtime/ws.ts:39 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |

### Stores and device preferences (`web/src/stores`)

| Item | Kind | File:line | Class | Evidence | Suggested action |
| --- | --- | --- | --- | --- | --- |
| `AuthMode` | type | web/src/stores/auth-modal.ts:7 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `MOBILE_ROOM_LAYOUT_KEY` | const | web/src/stores/device-prefs.ts:9 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `PLAYER_VOLUME_KEY` | const | web/src/stores/device-prefs.ts:10 | b | exported and used inside the module; only `device-prefs.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `PLAYER_MUTED_KEY` | const | web/src/stores/device-prefs.ts:11 | b | exported and used inside the module; only `device-prefs.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `AMBIENT_LIGHT_KEY` | const | web/src/stores/device-prefs.ts:12 | b | exported and used inside the module; only `device-prefs.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `SUBTITLES_ENABLED_KEY` | const | web/src/stores/device-prefs.ts:13 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `SUBTITLE_LANGUAGE_KEY` | const | web/src/stores/device-prefs.ts:14 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `POINTER_ACTIVATION_KEY` | const | web/src/stores/device-prefs.ts:15 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `POINTER_KEY_KEY` | const | web/src/stores/device-prefs.ts:16 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `POINTER_SHARING_KEY` | const | web/src/stores/device-prefs.ts:17 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `DEFAULT_MOBILE_ROOM_LAYOUT` | const | web/src/stores/device-prefs.ts:23 | b | exported and used inside the module; only `device-prefs.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `parseMobileRoomLayout` | function | web/src/stores/device-prefs.ts:26 | b | exported and used inside the module; only `device-prefs.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `DEFAULT_PLAYER_VOLUME` | const | web/src/stores/device-prefs.ts:30 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `parsePlayerVolume` | function | web/src/stores/device-prefs.ts:33 | b | exported and used inside the module; only `device-prefs.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `parsePlayerMuted` | function | web/src/stores/device-prefs.ts:42 | b | exported and used inside the module; only `device-prefs.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `DEFAULT_AMBIENT_LIGHT` | const | web/src/stores/device-prefs.ts:46 | b | exported and used inside the module; only `device-prefs.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `parseAmbientLight` | function | web/src/stores/device-prefs.ts:49 | b | exported and used inside the module; only `device-prefs.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `SubtitleEnabled` | type | web/src/stores/device-prefs.ts:55 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `parseSubtitleEnabled` | function | web/src/stores/device-prefs.ts:60 | b | exported and used inside the module; only `device-prefs.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `parseSubtitleLanguage` | function | web/src/stores/device-prefs.ts:65 | b | exported and used inside the module; only `device-prefs.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `DEFAULT_POINTER_ACTIVATION` | const | web/src/stores/device-prefs.ts:81 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `DEFAULT_POINTER_KEY` | const | web/src/stores/device-prefs.ts:82 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `parsePointerActivation` | function | web/src/stores/device-prefs.ts:86 | b | exported and used inside the module; only `device-prefs.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `parsePointerKey` | function | web/src/stores/device-prefs.ts:91 | b | exported and used inside the module; only `device-prefs.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `parsePointerSharing` | function | web/src/stores/device-prefs.ts:97 | b | exported and used inside the module; only `device-prefs.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `ActiveSeekPreview` | interface | web/src/stores/room-seek-preview.ts:7 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |

### Telemetry (`web/src/telemetry`)

| Item | Kind | File:line | Class | Evidence | Suggested action |
| --- | --- | --- | --- | --- | --- |
| `hashId` | function | web/src/telemetry/events.ts:13 | b | exported and used inside the module; only `events.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `driftBucket` | function | web/src/telemetry/events.ts:28 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `seekBucketSec` | function | web/src/telemetry/events.ts:40 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `roundedTimeSec` | function | web/src/telemetry/events.ts:45 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `RoomJoinOutcome` | type | web/src/telemetry/events.ts:76 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `logDriftCorrection` | function | web/src/telemetry/events.ts:144 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `logRemoteSeekApplied` | function | web/src/telemetry/events.ts:159 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `SyncDecisionLike` | interface | web/src/telemetry/events.ts:184 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `AuthFlow` | type | web/src/telemetry/events.ts:280 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `isDebugTelemetry` | function | web/src/telemetry/gate.ts:14 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `REDACTED` | const | web/src/telemetry/redact.ts:15 | b | exported and used inside the module; only `redact.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `isSensitiveKey` | function | web/src/telemetry/redact.ts:26 | b | exported and used inside the module; only `redact.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |
| `redactAttributeValue` | function | web/src/telemetry/redact.ts:54 | b | exported and used inside the module; only `redact.test.ts` imports it | keep if the pure helper is deliberately tested; otherwise remove or stop exporting |

### Utils (`web/src/utils`)

| Item | Kind | File:line | Class | Evidence | Suggested action |
| --- | --- | --- | --- | --- | --- |
| `PartitionedRooms` | interface | web/src/utils/myRooms.ts:6 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `StageItemState` | interface | web/src/utils/stageWait.ts:3 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |
| `StageWait` | interface | web/src/utils/stageWait.ts:9 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |

### Router (`web/src/router`)

| Item | Kind | File:line | Class | Evidence | Suggested action |
| --- | --- | --- | --- | --- | --- |
| `SessionSource` | interface | web/src/router/auth-guard.ts:9 | c | only same-file references; no importer | remove the `export` keyword (keep the definition) |

## Web — components, store state and actions

Every `.vue` file is referenced: each component name occurs in at least one other template or in `src/router/index.ts`; `App.vue` and all page components are routed or mounted. No component is orphaned. CSS: every class selector in `PlaylistPanel.css` and `RoomLayout.css` occurs in a template.

| Item | Kind | File:line | Class | Evidence | Suggested action |
| --- | --- | --- | --- | --- | --- |
| `usePlaylist.addLocalFile` | composable method | web/src/composables/usePlaylist.ts:210 | b | no production caller; only `usePlaylist.test.ts:90` calls it | remove, or stop returning it from `usePlaylist` |
| `usePlaylist.dispose` | composable method | web/src/composables/usePlaylist.ts:125 | c | registered on `onUnmounted` inside the composable; the returned member is never called | stop returning/exposing it |
| `useRoomFeed.presenceCount / presenceLines` | composable state | web/src/composables/useRoomFeed.ts:122 | c | returned from `useRoomFeed`; `Room.vue` destructures neither and rg finds no other reader | stop returning/exposing it |
| `useRoomSecurity.youtubeIframe` | composable state | web/src/composables/useRoomSecurity.ts:93 | c | returned at `:284` but no consumer; `Room.vue` gets `youtubeIframe` from `useRoomFeed` | stop returning/exposing it |
| `useRoomSecurity.dispose` | composable method | web/src/composables/useRoomSecurity.ts:165 | c | called by `onUnmounted` inside the composable; the returned member is never called through the controller | stop returning/exposing it |
| `useLocalShare.shareFile` | composable method | web/src/composables/useLocalShare.ts:252 | c | used only by `pickAndShare` in the same file; exported in the return object | stop returning/exposing it |
| `useLocalShare.refreshRestore` | composable method | web/src/composables/useLocalShare.ts:96 | c | called only internally; exported in the return object | stop returning/exposing it |
| `room store: activeRoomId, snapshotItems, presenceEntries, participantInfo, fallbackItems, viewerCapability, sponsorSettings, youtubeIframeOverride` | store state | web/src/stores/room.ts:353 | c | returned at lines 353-379 but read only inside `stores/room.ts`; `useRoomFeed`/`useRoomShell` expose the subset the pages consume | stop returning/exposing it |
| `airplaySupported` | computed state | web/src/components/player/skin/SkinTopControls.vue:25 | a | set on mount (`:87`) and never read; no AirPlay button is rendered; kept for the AirPlay backlog item | kept until the AirPlay item is decided |
| `airplay-enter` / `airplay-exit` icons | constant entries | web/src/components/player/skin/SkinIcon.ts:32 | a | registered in the icon map but no component renders either key; kept for the AirPlay backlog item | kept until the AirPlay item is decided |

## Web — WebSocket coverage versus the schema

Client message types come from `crates/schema/src/ws/client` (`serde(rename)` values plus the media constants). Server message types come from the `ServerMessage` variants in `crates/schema/src/ws/server/message.rs`; the fan-out carries the typed message, so the transport serializes it instead of re-parsing JSON. Handlers are the `socket.on('...')` calls under `web/src`.

| Message | Direction | Gap |
| --- | --- | --- |
| `room:delete` | sender | client schema has it; the web deletes through REST (`DELETE /api/rooms/{id}`) and never sends the message |
| `playlist:select` | sender | intentionally unsupported (server replies `selection_locked`); the client also never sends it |
| `local-media:webrtc:signal` | sender | no web sender and no handler; P2P signalling is unimplemented on the client |
| `local-media:webrtc:signal (server frame)` | handler | `ServerMessage` has the variant and the transport forwards it, but there is no `socket.on('local-media:webrtc:signal')` |

## Unwired functionality

The tables above treat every row as removable. Some rows are not leftovers: they are features that were built and tested but never connected to production, so the behaviour they describe does not happen. Each row below was traced from the entry point to the unused piece.

### Decisions (built, never connected; wire or remove)

| Feature | Built pieces | What is missing |
| --- | --- | --- |
| Ownership succession | `record_ownership_transfer` (the reason-carrying log helper), the `ownership.transferred` action-log label in web | `transfer_ownership_on_prune` is wired (SYNC-299): the owner's departure queues the room in `room:pending-prunes`, and the prune pass moves ownership. The prune entry has no `reason` field, so `record_ownership_transfer` has no production caller (tests only). Ownership transfer still has no UI. |
| P2P local media | `local-media:webrtc:signal` forwarding, its rate bucket and schema (`SignalType::Ice`/`Hangup`) | No `RTCPeerConnection` in web; local shares always go through the WS relay. |
| yt-dlp single-flight lock and negative cache | `with_extract_lock`, `HeartbeatGuard`, `fetch_with_neg_cache`, `media:ytdlp:neg:*`, `ResolveLease::begin`/`finish` | Production resolves use only the store's per-item lease (`first_play`); `ResolveLease` has no production caller. The same URL can be extracted concurrently by several rooms or items, and a failing URL is re-extracted on every retry. The lease heartbeat is SYNC-287. |
| AirPlay button | `airplaySupported` probe, `airplay-enter`/`airplay-exit` icons (`SkinTopControls.vue`, `SkinIcon.ts`) | No button is rendered. |
| Narrow settings menu | `SkinControlBar.vue:128` passes `tiny`; `SkinSettingsMenu` declares `compact`/`tiny` | `tiny` only hides the whole settings trigger and popover (`v-if="!tiny"`, below 240 px); there is no tiny layout. `compact` has a layout (`settingsMenuLayout.ts`). |

### Checked and kept

- `Store::release_room_slug` is called by `LiveRoomsRepo::release_claim` (room creation's rollback), so it stays.
- `subtitle-style.ts`: the module is used by the subtitle dialog and overlay; only some of its exports are test-only (see the web export tables).

## Summary

| Area | Class a (unused anywhere) | Class b (tests only) | Class c (unused-code-only / internal-only) |
| --- | --- | --- | --- |
| Rust | 4 | 48 | 7 |
| Web exported symbols | 0 | 69 | 137 |
| **Total** | **4** | **117** | **144** |

Separate from the class counts: 8 Valkey key rows (9 key patterns) have no production writer/reader, no SQL column lacks a reader or writer, and 4 WebSocket rows are missing on one side. No Cargo feature is unused.

## Uncertain items

- `AllowListError::Empty`: confirmed never constructed, but it is part of the public error enum and the guard deliberately skips empty entries; removing it changes the public error surface.
- `SignalType::Ice` / `SignalType::Hangup`: no Rust construction outside tests, but they are wire enums deserialized from client/server JSON; they are live as schema, not dead code.
- `THUMBNAIL_WIDTH`: ripgrep of stripped code shows no reference, but `format!("scale={THUMBNAIL_WIDTH}:-1")` uses inline capture at `crates/media/src/thumbnail/mod.rs:215`; it is live.
- `opt_string_lenient`, `opt_finite_lenient`, `opt_opt_string`, `opt_bool_lenient`: appear unused to identifier analysis but are named by `#[serde(deserialize_with = "...")]`; live.
- `PLAYLIST_MESSAGE_TYPES`: dead today, but it looks intended as the single list for router registration; a reviewer may prefer wiring it up over deleting it.
- Web class (c) export rows are mostly type aliases, option interfaces and helpers used inside their module. Removing the `export` keyword is safe, but some may be intentional API documentation; they are not dead code.
- 1 barrel-only API type (`MediaCheckApiResponse`) is exported from `web/src/api/index.ts` (and `web/src/api/http/index.ts`) but never imported. It may be kept for external consumers of the web package; the package is private, so the inventory treats it as dead.
- `presenceCount` / `presenceLines` are returned by `useRoomFeed` but unused; they may be intended for a future presence badge.
