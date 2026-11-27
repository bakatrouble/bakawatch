# Unused code inventory

Verified inventory of code with no production consumer, grouped by crate and web area. It extends the "Unused code" section of [findings.md](findings.md) and the per-area pages under `docs/architecture/`.

Method: every `pub`/`pub(crate)` item in `crates/*/src`, `src/`, `tests/` and `benches/` was extracted and each name was searched with ripgrep over the workspace (excluding `target/`, `.git/`, `web/node_modules/`, generated web code). References were classified as production code, test/bench code, import/re-export, comment, or string. Class (a) means no reference anywhere; (b) means referenced only by tests, benches or test helpers; (c) means referenced only from other unused code (web: the export is used only inside its defining module). Items that oas-forge consumes from doc comments, serde consumes from string attributes, or `format!` captures were treated as live and are listed under Uncertain.

Re-verified on `master 049e46f0` after the typing refactor, the unused-key cleanup, the web outer-behaviour pass and the Rust test-helper relocation: every remaining row was checked again with ripgrep. File:line values are current. Rows whose item was removed, or now has a production caller, were dropped. Classes were recomputed from the current reference counts. Web rows were checked against `web/src` and `web/e2e` (generated code excluded; barrel re-exports count as no use).

## Rust — class (a): no reference anywhere

| Item | Kind | File:line | Class | Evidence | Suggested action |
| --- | --- | --- | --- | --- | --- |
| `ResolveLease::begin` | method | crates/media/src/ytdlp/lease.rs:69 | a | no caller anywhere; only a doc link at `lease.rs:32`, and tests call `begin_with` | remove |

## Rust — class (b): referenced only by tests, benches or test helpers

| Item | Kind | File:line | Class | Evidence | Suggested action |
| --- | --- | --- | --- | --- | --- |
| `apply_seek` | function | crates/realtime/src/room/playback/mod.rs:178 | b | no production reference; tests at `crates/realtime/tests/unit/room/playback/wait_tests.rs:10` | remove with its tests, or wire it |
| `ResolveLease` | struct | crates/media/src/ytdlp/lease.rs:22 | b | re-exported by `ytdlp/mod.rs`; only tests use `begin_with` (`tests/ytdlp_backend.rs:25`) | remove with the lease feature, or wire it into `first_play` |
| `ResolveLease::finish` | method | crates/media/src/ytdlp/lease.rs:81 | b | only tests call it (`tests/ytdlp_backend.rs:96`) | remove with the lease feature, or wire it |

## Web — exported symbols never imported

Evidence for every row: the declaration is exported, but no file under `web/src` (generated code excluded) imports or otherwise consumes it. Class (a) has no reference even in tests; (b) is referenced only by `*.test.ts`. Each declaration was checked with ripgrep over `web/src` and `web/e2e`; barrel re-exports count as no use.

### Composables (`web/src/composables`)

| Item | Kind | File:line | Class | Evidence | Suggested action |
| --- | --- | --- | --- | --- | --- |
| `ActionPayloadMap` | interface | web/src/composables/actionLogParse.ts:28 | b | exported and used inside the module; only `actionLogLabel.test.ts` imports it | keep if the typed action map is deliberately tested; otherwise stop exporting |
| `KnownAction` | type | web/src/composables/actionLogParse.ts:53 | b | exported and used inside the module; only `actionLogLabel.test.ts` imports it | keep if the typed action map is deliberately tested; otherwise stop exporting |
| `UnknownActionLogEntry` | interface | web/src/composables/actionLogParse.ts:101 | b | exported and used inside the module; only `actionLogLabel.test.ts` imports it | keep if the typed action map is deliberately tested; otherwise stop exporting |

## Web — components, store state and actions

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
| AirPlay button | `airplaySupported` probe, `airplay-enter`/`airplay-exit` icons (`SkinTopControls.vue`, `SkinIcon.ts`) | No button is rendered. |
| Narrow settings menu | `SkinControlBar.vue:128` passes `tiny`; `SkinSettingsMenu` declares `compact`/`tiny` | `tiny` only hides the whole settings trigger and popover (`v-if="!tiny"`, below 240 px); there is no tiny layout. `compact` has a layout (`settingsMenuLayout.ts`). |

## Summary

| Area | Class a (unused anywhere) | Class b (tests only) | Class c (unused-code-only / internal-only) |
| --- | --- | --- | --- |
| Rust | 1 | 3 | 0 |
| Web exported symbols | 0 | 3 | 0 |
| **Total** | **1** | **6** | **0** |

Separate from the class counts: 4 WebSocket rows are missing on one side.

## Uncertain items

- `AllowListError::Empty`: confirmed never constructed, but it is part of the public error enum and the guard deliberately skips empty entries; removing it changes the public error surface.
- `SignalType::Ice` / `SignalType::Hangup`: no Rust construction outside tests, but they are wire enums deserialized from client/server JSON; they are live as schema, not dead code.
- `THUMBNAIL_WIDTH`: ripgrep of stripped code shows no reference, but `format!("scale={THUMBNAIL_WIDTH}:-1")` uses inline capture at `crates/media/src/thumbnail/mod.rs:215`; it is live.
- `opt_string_lenient`, `opt_finite_lenient`, `opt_opt_string`, `opt_bool_lenient`: appear unused to identifier analysis but are named by `#[serde(deserialize_with = "...")]`; live.
- `presenceCount` / `presenceLines` are returned by `useRoomFeed` but unused; they may be intended for a future presence badge.
