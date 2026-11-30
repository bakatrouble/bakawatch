# Shared components and conventions

Source: `web/app/components/common/LoadingRows.vue`, plus the patterns repeated
across the components in this folder.

## `LoadingRows.vue`

Purpose: skeleton rows for a list that is still loading. No text is drawn; the
label names the list for assistive technology.

Props (`withDefaults`):

| Prop | Type | Default | Meaning |
| --- | --- | --- | --- |
| `label` | `string` | required | `aria-label` of the status region |
| `rows` | `number` | `3` | number of skeleton bars |
| `rowClass` | `string` | `'h-12'` | height/spacing class per bar |

Emits/exposes: none. Children: `Skeleton`.

Template: `div.space-y-2[role=status][aria-label=label]` containing `rows`
skeletons, each `w-full motion-reduce:animate-none` plus `rowClass`,
`aria-hidden`. The `v-for="index in props.rows"` range starts at 1, so the keys
are `1..rows`.

Used by: `MyRoomsDialog` (3 rows, `h-14`), `PlaylistImportDialog` (2 rows,
`h-6`), `Admin.vue` (4 rows, `h-10`).

No functions beyond `defineProps`; no state, API or socket use.

## `BuildRevision.vue`

Source: `web/app/components/common/BuildRevision.vue`, reading `web/app/build-info.ts`.

Renders the seven-character git revision of the build in the app footer and the room
footer. The full value is the `title`. The Vite and Vitest configs define
`__APP_GIT_SHA__` from `web/git-revision.ts`: the `GIT_SHA` environment variable when set
(the Docker web stage passes it), else `git rev-parse HEAD`, else `unknown`. No state,
API or socket use.

## Patterns worth knowing when reading the components

**shadcn-vue imports.** Components import the vendored primitives per file from
`@/components/ui/<name>` (where a name clashes with a native element the import
is aliased, e.g. `Button as UiButton`). Nothing is registered globally.
`TooltipProvider` and the `Toaster` in `App.vue` are the only shared context.

**Modal pattern.** `Dialog` always stays mounted by `App.vue` (or by the parent
when the parent's `v-if` is the open condition). Two styles are in use:

1. Store-owned (`AccountDialog`, `MyRoomsDialog`, `SettingsDialog`,
   `AuthModal`): `open` comes from a Pinia ref; the component emits
   `update:open` (or writes the store) so the overlay, Escape and the close
   control all flip the same ref. `App.vue` binds with `v-model:open`.
2. Parent-owned with conditional mount (`DeleteRoomDialog`,
   `RoomSettingsDialog`, `PlaylistImportDialog`): the child may hard-code
   `:open="true"` (delete dialog) or take an `open` prop (settings), and the
   parent decides when it exists.

**Error text.** Forms print their own error strings (`text-red-400` /
`text-destructive`, sometimes `role="alert"`); room-wide failures use toasts
through `useRoomToast` (`error`, `warning`, `success`, `progress`,
`clearProgress`, `dispose`). `ApiError` messages from `web/app/api/http/*` are
already user-facing English, so components usually show `err.message` with a
generic fallback.

**Busy flags.** Each async action owns a boolean (`busy`, `displayBusy`,
`deleteBusy`, `settingsPending`, `sharing`, `importPending`, ...) that
disables the triggering controls and changes the button label
("Saving...", "Deleting...", "Importing..."). None of the components guards against
double submits beyond these flags (except `myRooms.load()` and the controller
`sendPatch`/`share` functions, which check their own in-flight state).

**Lists and keys.** Playlist rows key by item id; log rows by the synthesized
`roomId:at:index`; room rows by `roomId`; user rows by `uid`; preview entries by
`entryId`. The my-rooms sections are keyed by their fixed `key`.

**Styling.** SFCs use scoped `<style>` blocks that start with
`@reference "../../style.css"` (or `"../style.css"`) and Tailwind `@apply`.
Larger rule sets were extracted into plain CSS files imported by the component
or page (`PlaylistPanel.css`, `RoomLayout.css`). Design tokens are the theme
classes (`bg-card`, `border-border`, `text-muted-foreground`, `text-destructive`,
`bg-primary`, ...). A few surfaces bypass the theme deliberately: the
`ControlPanel`/`Control` page uses grey/blue Tailwind colours on black.

**Accessibility conventions.** Icon-only buttons always carry `aria-label` and
`title`; toggle-like buttons use `aria-pressed`; tab rows use `role="tablist"` /
`role="tab"` and `aria-selected` (docs bar) or `aria-pressed` (room sidebar
tabs); loading regions use `role="status"` with a label; live error lines use
`role="alert"`; skeletons are `aria-hidden`; the room stage is
`aria-label="player"`; the mobile sheet close strip and the header icon buttons
carry labels. Animations are disabled under `prefers-reduced-motion` (skeletons,
ambient glow, sheet pill, track transitions).

**Navigation.** Components never import the router except for the account
flows (`AccountControls`, `AccountDialog`, `AuthModal`) and the room
rename/delete paths (`Room.vue` via composables). Room links use
`{name:'room', params:{id}}`; the docs bar and footer use literal paths.
