# Unused code inventory

Verified inventory of code with no production consumer, grouped by crate and web area. It extends the "Unused code" section of [findings.md](findings.md) and the per-area pages under `docs/architecture/`.

Method: every `pub`/`pub(crate)` item in `crates/*/src`, `src/`, `tests/` and `benches/` was extracted and each name was searched with ripgrep over the workspace (excluding `target/`, `.git/`, `web/node_modules/`, generated web code). References were classified as production code, test/bench code, import/re-export, comment, or string. Class (a) means no reference anywhere; (b) means referenced only by tests, benches or test helpers; (c) means referenced only from other unused code (web: the export is used only inside its defining module). Items that oas-forge consumes from doc comments, serde consumes from string attributes, or `format!` captures were treated as live and are listed under Uncertain.

Re-verified on `master 049e46f0` after the typing refactor, the unused-key cleanup, the web outer-behaviour pass, the Rust test-helper relocation and the ResolveLease/AirPlay/exposure pass: every remaining row was checked again with ripgrep. File:line values are current. Rows whose item was removed, or now has a production caller, were dropped. Classes were recomputed from the current reference counts. Web rows were checked against `web/src` and `web/e2e` (generated code excluded; barrel re-exports count as no use).

## Rust — class (b): referenced only by tests, benches or test helpers

| Item | Kind | File:line | Class | Evidence | Suggested action |
| --- | --- | --- | --- | --- | --- |
| `apply_seek` | function | crates/realtime/src/room/playback/mod.rs:178 | b | wrapper of `apply_seek_logged(..., log_entry = true)`; production calls `apply_seek_logged` directly (command path and sponsor paths), only `wait_tests.rs` calls the wrapper | remove the wrapper, or use it in the command path |

## Web — exported symbols never imported

Evidence for every row: the declaration is exported, but no file under `web/src` (generated code excluded) imports or otherwise consumes it. Class (a) has no reference even in tests; (b) is referenced only by `*.test.ts`. Each declaration was checked with ripgrep over `web/src` and `web/e2e`; barrel re-exports count as no use.

### Composables (`web/src/composables`)

| Item | Kind | File:line | Class | Evidence | Suggested action |
| --- | --- | --- | --- | --- | --- |
| `ActionPayloadMap` | interface | web/src/composables/actionLogParse.ts:28 | b | exported and used inside the module; only `actionLogLabel.test.ts` imports it | keep if the typed action map is deliberately tested; otherwise stop exporting |
| `KnownAction` | type | web/src/composables/actionLogParse.ts:53 | b | exported and used inside the module; only `actionLogLabel.test.ts` imports it | keep if the typed action map is deliberately tested; otherwise stop exporting |
| `UnknownActionLogEntry` | interface | web/src/composables/actionLogParse.ts:101 | b | exported and used inside the module; only `actionLogLabel.test.ts` imports it | keep if the typed action map is deliberately tested; otherwise stop exporting |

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
| Narrow settings menu | `SkinControlBar.vue:128` passes `tiny`; `SkinSettingsMenu` declares `compact`/`tiny` | `tiny` only hides the whole settings trigger and popover (`v-if="!tiny"`, below 240 px); there is no tiny layout. `compact` has a layout (`settingsMenuLayout.ts`). |

## Summary

| Area | Class a (unused anywhere) | Class b (tests only) | Class c (unused-code-only / internal-only) |
| --- | --- | --- | --- |
| Rust | 0 | 1 | 0 |
| Web exported symbols | 0 | 3 | 0 |
| **Total** | **0** | **4** | **0** |

Separate from the class counts: 4 WebSocket rows are missing on one side.

## Uncertain items

- `AllowListError::Empty`: confirmed never constructed, but it is part of the public error enum and the guard deliberately skips empty entries; removing it changes the public error surface.
- `SignalType::Ice` / `SignalType::Hangup`: no Rust construction outside tests, but they are wire enums deserialized from client/server JSON; they are live as schema, not dead code.
- `THUMBNAIL_WIDTH`: ripgrep of stripped code shows no reference, but `format!("scale={THUMBNAIL_WIDTH}:-1")` uses inline capture at `crates/media/src/thumbnail/mod.rs:215`; it is live.
- `opt_string_lenient`, `opt_finite_lenient`, `opt_opt_string`, `opt_bool_lenient`: appear unused to identifier analysis but are named by `#[serde(deserialize_with = "...")]`; live.
