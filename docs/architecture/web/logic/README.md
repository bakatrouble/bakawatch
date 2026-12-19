# Frontend logic modules

This folder documents the non-visual frontend code of the web app in
`web/app`: the WebSocket client, the Pinia stores, the room and playlist
composables, the REST client layer, the router, the browser telemetry layer and
the small pure helpers. Vue components (`web/app/components`, `web/app/pages`)
and the player engine (`web/app/player`) are out of scope; they are referenced
only where a module in this scope calls into them.

Generated code (`web/app/realtime/generated/`, `web/app/api/generated/`) is not
documented line by line. Its exported type and function names are listed where
the hand-written code depends on them.

Tests (`*.test.ts`) are out of scope.

## Files

| File | Contents | Source files |
| --- | --- | --- |
| [realtime.md](realtime.md) | `RoomSocket` transport, reconnect loop, join protocol; flat-envelope flattening and narrowing; wire types | `web/app/realtime/ws.ts`, `web/app/realtime/envelope.ts`, `web/app/realtime/wire-types.ts` |
| [stores.md](stores.md) | Pinia stores: room state, presence helpers, control clock, local source, remote pointers, seek preview, device prefs, session, my rooms, dialog visibility | `web/app/stores/*.ts` |
| [composables-room.md](composables-room.md) | Room page lifecycle and shell: connection, feed facade, join password, playback senders, presence reporter, shared pointer, toasts, sidebar/sheet layout | `web/app/composables/useRoomConnection.ts`, `useRoomFeed.ts`, `useRoomJoin.ts`, `useRoomPlayback.ts`, `useRoomShell.ts`, `useRoomSidePanel.ts`, `useRoomToast.ts`, `useRoomErrorToast.ts`, `useJoinPassword.ts`, `usePresenceReporter.ts`, `useCursorPointer.ts`, `useSeekPreview.ts`, `useConnectionToast.ts`, `useBufferingWaitToast.ts`, `useSponsorBlockToasts.ts`, `useSidebarCollapsed.ts`, `useBottomSheet.ts`, `useMobileRoomLayout.ts` |
| [composables-playlist.md](composables-playlist.md) | Playlist controller, pure message parsing, import selection, drag reorder, action-log parsing and labels | `web/app/composables/usePlaylist.ts`, `playlistMessages.ts`, `playlistImport.ts`, `playlistDrag.ts`, `useActionLog.ts`, `actionLogParse.ts`, `actionLogLabel.ts` |
| [composables-media.md](composables-media.md) | Local-file sharing, FSA/IndexedDB helpers, viewer stream/caption preferences, local-source 403 retry, volume persistence, copied flag | `web/app/composables/localMediaFiles.ts`, `useLocalShare.ts`, `useLocalSourceRetry.ts`, `useViewerMediaPreferences.ts`, `usePlayerVolume.ts`, `useCopiedFlag.ts` |
| [composables-misc.md](composables-misc.md) | Room settings (password/role/IFrame/name/slug/SponsorBlock), participant moderation, delete flow, session wrapper, password minimum, hash identity, control URL | `web/app/composables/useRoomSecurity.ts`, `useParticipantModeration.ts`, `useRoomDelete.ts`, `useSession.ts`, `usePasswordMinLength.ts`, `useHashIdentity.ts`, `controlUrl.ts` |
| [api.md](api.md) | REST client: active API object, shared contracts, Pinia Colada query/mutation definitions, HTTP wrappers per area, problem-details mapping | `web/app/api/**` (without `generated/`) |
| [router.md](router.md) | Route table, global guard, `/account` redirect entry, navigation telemetry | `web/app/router/index.ts` |
| [telemetry.md](telemetry.md) | Telemetry gate and lazy SDK loading, Sentry client, redaction, the event helper catalogue | `web/packages/shared/src/telemetry/*.ts`, `web/packages/api/src/http/telemetry.ts` |
| [utilities.md](utilities.md) | Room title and media link helpers, stage wait state, my-rooms partition, frontend constants | `web/app/utils/*.ts`, `web/app/constants.ts` |

## How the modules fit together

```mermaid
flowchart TB
    main["main.ts"] --> router["router/index.ts"]
    main -->|"dynamic import when enabled"| sdk["telemetry/browser.ts"]
    router --> session["composables/useSession.ts"]
    router --> accountDialog["stores/account-dialog.ts"]

    pages["pages/*.vue"] --> composables["composables/*"]
    composables --> stores["stores/*"]
    composables --> ws["realtime/ws.ts"]
    composables --> api["api/index.ts + api/http/*"]
    stores --> ws
    stores --> player["player/* (out of scope)"]
    ws --> envelope["realtime/envelope.ts"]
    ws --> generatedWs["realtime/generated/client.ts"]
    ws --> telemetry["telemetry/events.ts"]
    api --> generatedSdk["api/generated/sdk.gen.ts"]
    api --> telemetry
    telemetry --> gate["telemetry/gate.ts"]
    gate -.->|"emitter registered by"| sdk
    sdk --> redact["telemetry/redact.ts"]
```

Reading order for a newcomer: `realtime.md` (how server frames arrive), then
`stores.md` (where they land), then `composables-room.md`,
`composables-playlist.md` and `composables-media.md` (who binds them to the
page), then `composables-misc.md`, `api.md` and `router.md`, then
`telemetry.md` and `utilities.md`.

## Conventions used in these documents

- Every exported symbol is listed with its purpose, inputs, output and side
  effects. Internal (non-exported) functions are documented in a separate table
  per file so the exported API stays readable.
- "WS send" means `RoomSocket.send` / `sendBinary`, "HTTP call" means a request
  through `web/app/api/http/*`. "localStorage" means `@vueuse/core`'s
  `useLocalStorage` unless stated otherwise.
- Line numbers are not given; symbol names are stable and greppable.
- Where a source comment and the code disagree, the document states what the
  code does and notes the comment.
