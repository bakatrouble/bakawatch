# Frontend components and pages

This folder documents the Vue 3 single-file components of the web app in
`web/src/components` (except `components/player/`, which has its own scope),
the route pages in `web/src/pages`, and the application bootstrap
(`web/src/main.ts`, `web/src/App.vue`). About 6.2k lines of `.vue` and TypeScript.

Each component entry records: purpose, props, emits, exposed API, child
components, stores/composables it uses, the HTTP calls and WebSocket frames it
causes, each user action it handles, and every function in its script block.
Facts only; where code is ambiguous the text says "unclear".

Non-visual modules (stores, composables, router, API wrappers) are documented in
[../logic/README.md](../logic/README.md) and are only summarised here where a
component's behaviour depends on them.

## Files

| File | Contents | Source files |
| --- | --- | --- |
| [app-shell.md](app-shell.md) | Bootstrap order, the app shell, global dialogs, route table, navigation guard, component/page trees | `web/src/main.ts`, `web/src/App.vue`, `web/src/router/index.ts`, `web/src/stores/{account-dialog,auth-modal,my-rooms,settings-dialog}.ts` |
| [account-admin.md](account-admin.md) | Header account menu, site-admin users and rooms tables, the `/admin` page | `components/account/AccountControls.vue`, `components/admin/*.vue`, `pages/Admin.vue` |
| [auth.md](auth.md) | Global auth modal, login/register/password forms, `/login` and `/register` pages | `components/auth/*.vue`, `pages/Login.vue`, `pages/Register.vue` |
| [dialogs.md](dialogs.md) | Account dialog, My rooms dialog, device Settings dialog | `components/dialogs/*.vue` |
| [landing-docs.md](landing-docs.md) | Landing page, media tester, API reference pages and bar, legal placeholders | `pages/Landing.vue`, `components/playlist/MediaTester.vue`, `components/docs/DocsBar.vue`, `pages/Docs*.vue`, `pages/{Imprint,Privacy,Terms}.vue` |
| [playlist.md](playlist.md) | Playlist panel, per-row actions, import dialog, hidden file input, unsupported-media view | `components/playlist/*.vue` |
| [room-page.md](room-page.md) | The `/room/:id` page: socket lifecycle, shell wiring, every event handler and sender | `pages/Room.vue` |
| [room-shell.md](room-shell.md) | Room header, footer, skeleton, stage with ambient light, player area, sidebar/sheet parts | `components/room/{RoomHeader,RoomFooter,RoomSkeleton,RoomStage,RoomPlayerArea,RoomStageEmpty,RoomSidebar*,RoomSheet*,EmbedsPopover,DeleteRoomDialog,JoinPasswordPrompt}.vue`, `ambient-light.ts`, `sidebar-tab.ts`, `RoomLayout.css` |
| [room-settings-presence.md](room-settings-presence.md) | Room settings dialog and form, SponsorBlock section, viewer list and presence helpers | `components/room/{RoomSettingsDialog,RoomSettings,RoomSponsorBlockSettings,RoomPresence,RoomPresenceRow}.vue`, `presence-view.ts` |
| [logs.md](logs.md) | Room action-log list, panel and collapsible section | `components/logs/*.vue` |
| [player-control-pages.md](player-control-pages.md) | Standalone player, embed and phone-control pages, plus the control panel | `pages/{Player,Embed,Control}.vue`, `components/room/ControlPanel.vue` |
| [common.md](common.md) | Shared low-level pieces and conventions (skeletons, dialog pattern, UI library usage) | `components/common/LoadingRows.vue` |

## Component inventory

42 components in scope, 15 pages.

| Folder | Components |
| --- | --- |
| `components/account` | `AccountControls` |
| `components/admin` | `AdminRooms`, `AdminUsers` |
| `components/auth` | `AuthModal`, `LoginForm`, `PasswordForm`, `RegisterForm` |
| `components/common` | `LoadingRows` |
| `components/dialogs` | `AccountDialog`, `MyRoomsDialog`, `SettingsDialog` |
| `components/docs` | `DocsBar` |
| `components/logs` | `LogList`, `LogPanel`, `RoomActionLog` |
| `components/playlist` | `LocalFilePicker`, `MediaTester`, `MediaUnsupportedView`, `PlaylistImportDialog`, `PlaylistPanel`, `PlaylistRowActions` |
| `components/room` | `ControlPanel`, `DeleteRoomDialog`, `EmbedsPopover`, `JoinPasswordPrompt`, `RoomFooter`, `RoomHeader`, `RoomPlayerArea`, `RoomPresence`, `RoomPresenceRow`, `RoomSettings`, `RoomSettingsDialog`, `RoomSheetHandle`, `RoomSheetPill`, `RoomSidebarActions`, `RoomSidebarBody`, `RoomSidebarHead`, `RoomSidebarTabs`, `RoomSkeleton`, `RoomSponsorBlockSettings`, `RoomStage`, `RoomStageEmpty` |
| `pages` | `Admin`, `Control`, `DocsRedocRest`, `DocsRedocWs`, `DocsScalarRest`, `DocsScalarWs`, `Embed`, `Imprint`, `Landing`, `Login`, `Player`, `Privacy`, `Register`, `Room`, `Terms` |

`components/playlist/PlaylistPanel.css` holds the panel's non-Tailwind rules;
`components/room/RoomLayout.css` holds the room layout, track and sheet rules;
`components/room/presence-view.ts`, `sidebar-tab.ts` and `ambient-light.ts` are
small pure helpers co-located with their components.

## Global shape

All pages render inside the shell from `App.vue`. Three dialogs and the auth
modal are mounted once at shell level and toggled through Pinia stores, so any
page can open them without owning state.

```mermaid
flowchart TB
    main["main.ts"] --> app["App.vue"]
    app --> header["App header (AccountControls)"]
    app --> rv["router-view"]
    app --> footer["App footer (links)"]
    app --> authModal["AuthModal"]
    app --> accountDialog["AccountDialog"]
    app --> myRooms["MyRoomsDialog"]
    app --> settingsDialog["SettingsDialog"]

    rv --> landing["Landing"]
    rv --> room["Room"]
    rv --> embed["Embed"]
    rv --> player["Player"]
    rv --> control["Control"]
    rv --> login["Login"]
    rv --> register["Register"]
    rv --> admin["Admin"]
    rv --> docs["Docs (4 variants)"]
    rv --> legal["Imprint / Privacy / Terms"]
```

## Conventions used across the components

- Nuxt UI components (`@nuxt/ui/components/*.vue`) are imported explicitly per
  file; the plugin is registered once in `main.ts` via `app.use(ui)`. `UApp` in
  `App.vue` provides the toaster (bottom centre).
- Server state is read through Pinia Colada queries (`web/src/api/queries.ts`)
  and written through `defineMutation` wrappers (`web/src/api/mutations.ts`);
  stores such as `stores/room.ts` and `stores/session.ts` are the other state
  holders. Device-only preferences live in `stores/device-prefs.ts`
  (`localStorage`, never sent to the server).
- Components that need the socket do not open one; the page owns the
  `RoomSocket` and passes a controller object (e.g. `PlaylistController`,
  `RoomSecurityController`, `LocalShareController`) down as a prop. Controllers
  are plain objects holding refs, so child components alias the refs they need.
- REST mutation answers are mostly ignored: the server fans out a fresh
  `room:snapshot` after every room mutation, and the room store's snapshot
  handler is the single source of truth for playlist, settings and presence.
- Telemetry is emitted from the API/composable layer, not from components,
  with the room slug (never the display name or URL path) as the room key.
- Tests (`*.test.ts`) are out of scope and were not used as evidence.
