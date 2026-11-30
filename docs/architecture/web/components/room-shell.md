# Room shell components

Source: `web/app/components/room/RoomHeader.vue`, `RoomFooter.vue`,
`RoomSkeleton.vue`, `RoomStage.vue`, `RoomPlayerArea.vue`, `RoomStageEmpty.vue`,
`RoomSidebarHead.vue`, `RoomSidebarBody.vue`, `RoomSidebarTabs.vue`,
`RoomSidebarActions.vue`, `RoomSheetHandle.vue`, `RoomSheetPill.vue`,
`EmbedsPopover.vue`, `DeleteRoomDialog.vue`, `JoinPasswordPrompt.vue`,
`RoomLayout.css`, `sidebar-tab.ts`, `ambient-light.ts`.

These are the frame around the player and the sidebar. None of them opens a
socket or calls REST directly; the page in [room-page.md](room-page.md) owns the
state and passes controllers down.

## `sidebar-tab.ts`

```ts
export type SidebarTab = 'playlist' | 'logs' | 'watchers';
```

`watchers` exists only in the bottom sheet; the side panel and desktop column
show the viewer list under the other content.

## `RoomLayout.css`

Imported by `pages/Room.vue` (comment: the rules live in a file because of the
old page line cap). It defines:

- `.room-page { overflow-x: clip }` — clips the glow and the closed panel.
- `.room-layout` — the viewport of stage + sidebar; `--room-panel-width: 85vw`;
  `overflow: clip` with `overflow-clip-margin: 5rem` so the ambient ring
  overhangs.
- `.room-track` — flex row, `transition: transform 200ms`; with
  `.room-track-open` it translates left by the panel width plus 0.75 rem (the
  `lg` media query cancels the transform).
- `.room-main` — `flex: 0 0 100%` on narrow screens (the stage column).
- `.room-stage` — rounded black box, `z-1`, `overflow: hidden`; with
  `data-ambient="on"` the player's own black fills become transparent so the
  bars glow shows.
- `.room-sidebar` — narrow screens: `flex: 0 0 var(--room-panel-width)`, hidden
  with `visibility: hidden` (delayed 200 ms) when `room-sidebar-collapsed`.
- `.room-sidebar-inner` — scrollable content area.
- `.room-sheet-handle`, `.room-sheet-close` — hidden outside sheet mode.
- `.room-strip-close` — the clickable strip left of the open panel; hidden from
  `lg` up and in sheet mode.
- `@property --sheet-drag` — the sheet's pull-down distance; `.room-layout-sheet`
  transitions it over 200 ms unless `.room-layout-dragging`.
- Sheet layout: the track becomes a column, the stage's height is
  `100cqw * 9/16 + --sheet-drag`, the sidebar fills the rest with a top radius
  and shadow; the open layout runs over the footer (`margin-bottom: -3rem`) and
  the page drops its bottom padding.
- `@media (min-width: 1024px)`: the track never translates; the sidebar is a
  fixed 22 rem column whose width and margin animate to zero when collapsed.
- No transitions under `prefers-reduced-motion`.

## `RoomHeader.vue`

Purpose: the room top bar — brand, room title with copy-link, playback badge,
media author/name, sidebar toggle, account controls.

Props: `slug: string`, `panelOpen: boolean`, `paused: boolean | null`,
`mediaName: string`, `mediaAuthor: string | null`, `mediaSourceUrl: string`.
Emits: `toggle-panel`. Exposes: `focusToggle()`.

Children: `AccountControls`, `Button`, icons `Check`, `Copy`,
`PanelRightClose`, `PanelRightOpen`.

Stores/helpers: `useRoomStore()` (for `displayName`), `useCopiedFlag()`,
`originalMediaLink`, `headerAuthor`, `roomTitle`.

Computed/state:

- `title = roomTitle(slug, roomStore.displayName)` — display name or slug.
- `authorName = headerAuthor(mediaAuthor)` — trimmed or null.
- `mediaLink = originalMediaLink(mediaSourceUrl)` — http(s) URL or null.
- `{copied, set: setCopied} = useCopiedFlag()` — `copied` resets after 2 s.
- `panelToggle = ref<ComponentPublicInstance | null>` — the toggle button ref.
- `playbackLabel` — `'Idle'` when `paused === null`, `'Paused'` when true,
  `'Playing'` otherwise.

Functions:

- `focusToggle()` — focuses the toggle button's root element
  (`panelToggle.value?.$el`). Exposed so the page/side-panel can return focus
  after closing on a narrow screen.
- `copyRoomLink(): Promise<void>` — copies
  `` `${window.location.origin}/room/${slug}` `` to the clipboard; on success
  `setCopied(true)`, on failure `setCopied(false)` (no error text).

Template: brand link `/`; divider; heading `Room <title>` plus the copy button
(icon switches to a check while `copied`, `title="Copied"`); status area with
the playback badge, author (when set), an en dash when both author and media
name exist, and the media name as an external link when `mediaSourceUrl` is
http(s), otherwise plain truncated text; controls area with the panel toggle
(`aria-label`/`title` "Hide panel"/"Show panel", `aria-pressed=panelOpen`) and
`AccountControls`.

Scoped CSS gives a three-row phone layout (brand+controls, title, status) and a
single row from `sm`; icon-only buttons grow to a 2.75 rem hit area on coarse
pointers.

User actions: copy button → `copyRoomLink`; toggle → emit `toggle-panel`; brand
link navigates home.

## `RoomFooter.vue`

Purpose: the room page footer row: copyright, a slot (the sheet pill), and a
"Terms and conditions" link.

Props/emits/exposes: none (script only defines `const _window = window`).

Template: `© 2026 bakawatch`, `<slot />`, nav with one anchor `href="#"` whose
click is prevented and calls `_window.open('https://www.youtube.com/watch?v=dQw4w9WgXcQ', '_blank')`.
The in-code behaviour is a link to an external YouTube video, not the Terms
page; the label is misleading by design (it is plainly what the code does).

## `RoomSkeleton.vue`

Purpose: placeholder until the room exists (the page renders it when
`room === null`): a header row of skeleton bars, the stage block and a sidebar
block.

Props/emits/exposes: none; no functions. Uses `Skeleton` only.

Accessibility: wrapper `role="status" aria-label="Loading room" aria-busy="true"`;
the inner layout is `aria-hidden`. The sidebar placeholder is `hidden lg:flex`
(matches the real desktop column); nothing is drawn for the closed narrow-screen
sheet/panel. All skeletons use `motion-reduce:animate-none`.

## `RoomStage.vue`

Purpose: the stage frame around the player plus the ambient-light glow. The slot
holds the player/prompt/empty card.

Props:

| Prop | Type | Meaning |
| --- | --- | --- |
| `getMediaElement` | `() => HTMLVideoElement \| null` | the active `<video>`, or null (YouTube iframes have none) |
| `itemId` | `string \| null` (optional) | changing it resets the glow |

Emits/exposes: none. Children: `slot`, four `<canvas>` elements.

Stores/composables: `useDevicePrefsStore()` → `ambientLight` (default on),
`useMediaQuery('(prefers-reduced-motion: reduce)')`, `useTemplateRef` for
`outerA`, `outerB`, `barsA`, `barsB`.

Constants: `OUTER_OPACITY = 0.5`, `BARS_OPACITY = 0.35`,
`STATE_POLL_MS = 200`, `FADE_MS = 600`. Sample size 16×9
(`AMBIENT_SAMPLE_WIDTH/HEIGHT` from `ambient-light.ts`).

Module-level (component-scope) mutable state: `active` (a sampled frame is on
screen), `front` (which of the two layers is in front), `timer`, `video` (bound
element), `sourceKey`, `blockedKey` (a source that threw SecurityError),
`sampledKey` (last still under reduced motion), `lastSampleAt`, `sampleSoon`,
`scratch` (offscreen 16×9 canvas).

Functions:

- `pairs()` — returns the two layer pairs (outer, bars) as `[back, front]`
  canvas tuples.
- `keyOf(element)` — `` `${itemId}|${element.currentSrc}` ``; a new key means a
  new picture.
- `clearLayer(canvas)` — clears the 16×9 canvas.
- `resetGlow()` — sets `active = false`, clears `sampledKey`/`lastSampleAt` and
  both canvas pairs.
- `scratchCanvas()` — lazily creates and returns the offscreen 16×9 canvas.
- `readable(element)` — `blockedKey !== key` and `readyState >= HAVE_CURRENT_DATA`
  and `videoWidth > 0` and `canReadSource(currentSrc, crossOrigin, origin)`.
- `drawFrame(element, key)` — draws the element downscaled into the scratch
  canvas, reads the pixels (`readFramePixels`); a `null` read marks the key
  `blockedKey` and turns the glow off; otherwise records `sampledKey` and
  `lastSampleAt`, turns the glow off when `!frameHasLight(pixels)`, then copies
  the scratch into the hidden layer of both pairs, flips `front` and sets
  `active = true`. A `drawImage` throw (media mid-rebuild) returns and the next
  poll retries.
- `onMediaEvent()` — sets `sampleSoon = true` (bound to `seeked`,
  `loadedmetadata`, `emptied`, `play`).
- `bind(element)` — removes the four listeners from the previous element when it
  differs, stores the new one and adds them (null removes only).
- `tick()` — the 200 ms poll: rebinds when `getMediaElement()` changed;
  if the setting is off or there is no element it resets (if active) and
  returns; resets and marks a new frame when the source key changed; returns for
  a blocked key; resets when not readable; otherwise samples when `sampleSoon`,
  or when `shouldSampleFrame({enabled, visible, paused, readable:true})` and
  `sampleDue(elapsed, reducedMotion, sampledKey === key)`.
- `start()` — idempotent: `tick()` once, then `setInterval(tick, 200)`.
- `stop()` — clears the interval.
- `layerOpacity(index, strength)` — `strength` when active and `index` is the
  front layer, else 0.
- Watches: `ambientLight` starts/stops (and resets on off); `props.itemId`
  resets and marks `sampleSoon`.
- Lifecycle: `onMounted` starts when the setting is on; `onBeforeUnmount` stops,
  unbinds the element and drops the scratch canvas.

Template: `.room-stage-frame` containing the outer glow (`v-if="ambientLight"`,
four-layer pairs with `opacity` and `transition-duration` from
`layerOpacity`/`FADE_MS`, `0s` under reduced motion) and
`section.room-stage` (`aria-label="player"`, `data-ambient` on/off) with the bars
glow inside and the slot.

Sampling rules from `ambient-light.ts`:

- `shouldSampleFrame`: enabled, tab visible, video playing, pixels readable.
- `sampleDue`: every 200 ms normally; under reduced motion only once per source.
- `canReadSource`: `blob:`/`data:` always; same-origin always; cross-origin only
  when the element loaded with `crossOrigin` `anonymous`/`use-credentials`.
- `frameHasLight`: brightest channel ≥ 8 (black frames glow nothing).
- `readFramePixels`: `getImageData`, returning `null` on a SecurityError.

## `RoomPlayerArea.vue`

Purpose: the stage column — `RoomStage` wrapping the join-password prompt, the
player, or the empty card.

Props:

| Prop | Type |
| --- | --- |
| `currentSrc` | `string` — room's default playable URL; empty shows the empty card |
| `src` | `string` — the source actually loaded (preferred stream/audio) |
| `useHls` | `boolean` |
| `item` | `PlaylistSnapshotItem \| null` (optional) |
| `name` | `string` — placeholder name |
| `sponsorMarks` | `SponsorMark[]` (optional) |
| `playbackRate` | `number` |
| `roomId` | `string \| null` (optional) |
| `youtubeIframe` | `boolean` (optional) |
| `remoteSeeker` | `string \| null` (optional) |
| `remotePointers` | `RemotePointerView[]` (optional) |
| `advanceOnEnded` | `string \| null` (optional) |
| `streams` | `StreamChoice[]` (optional) |
| `captions` | `CaptionChoice[]` (optional) |
| `streamId` | `string \| null` (optional) |
| `caption` | `CaptionSelection` |
| `needsPassword` | `boolean` |
| `passwordInvalid` | `boolean` |
| `inert` | `boolean` — narrow screen with the side panel open puts the stage out of reach |

Emits: `submit(password)`, `ready`, `local-play`, `local-pause`,
`local-seek(positionSec)`, `local-seek-progress(positionSec)`,
`local-ended(itemId)`, `presence-change`, `seek-preview(active, targetMs)`,
`cursor-point(active, x?, y?)`, `stream-change(id | null)`.

Exposes: `getPlayer(): RoomPlayerApi | null` — the page's handle for sync,
prefs and presence.

Children: `RoomStage`, `JoinPasswordPrompt`, `RoomPlayer`, `RoomStageEmpty`.

Functions:

- `onSeekPreview(active, targetMs)` — forwards to `emit('seek-preview', ...)`
  (a named handler so the payload survives; inline multi-arg emits would drop
  arguments in the template).
- `onCursorPoint(active, x?, y?)` — forwards to `emit('cursor-point', ...)`.

Template: `div.room-main :inert` → `RoomStage` with
`:get-media-element="() => player?.getMediaElement() ?? null"` and
`:item-id="item?.id ?? null"`. Inside: `JoinPasswordPrompt` when
`needsPassword`; otherwise `RoomPlayer` when `currentSrc !== ''` (all props
forwarded, including `mime-type`, `chapters`, `source-url`, `item-id`,
`advance-on-ended`, `streams`, `captions`, `stream-id`, `caption`) or
`RoomStageEmpty`.

## `RoomStageEmpty.vue`

Purpose: the stage placeholder when the current item has no playable URL.

Props: `name: string`, `item: {ingestStatus, sourceUrl, playableUrl} | null`.
Emits/exposes: none.

Computed `wait = stageWait(item)` (`utils/stageWait.ts`):

| Item state | spinner | text |
| --- | --- | --- |
| null or `ingestStatus === 'error'` | false | null |
| `resolving` | true | "Resolving..." |
| no source and no playable URL | true | "Waiting for the owner's file..." |
| otherwise | true | "Preparing..." |

Renders a centred loading icon (when `wait.spinner`, motion-reduce safe), the
name and the text. No interactions.

## `RoomSidebarTabs.vue`

Purpose: the Playlist / Logs / Watchers switch.

Props: `panelTab: SidebarTab`, `showWatchers: boolean`. Emits:
`update:tab(value)`. No functions; each button emits its fixed value on click.
`aria-pressed` and the `secondary` variant (the others `ghost`) mark the active tab. Watchers button
renders only when `showWatchers` (sheet mode). Fieldset legend is `sr-only`.

## `RoomSidebarActions.vue`

Purpose: the Embeds popover plus the settings gear.

Props: `roomId: string`, `canMutate: boolean`, `canSettings: boolean`. Emits:
`settings-click`. Children: `EmbedsPopover`, `Button`, `SettingsIcon`.

Clicking the gear emits `settings-click` (only rendered when `canSettings`).
`EmbedsPopover` receives `room-id` and `can-mutate`.

## `RoomSidebarHead.vue`

Purpose: the sidebar title row.

Props: `panelTab`, `showWatchers`, `roomId`, `canMutate`, `canSettings`.
Emits: `update:tab(value)`, `settings-click`, `close`.

Children: `RoomSidebarTabs`, `RoomSidebarActions`, `Button` with `XIcon`.

Pass-through only: tab changes forward to `update:tab`, actions' settings event
forwards, the X emits `close` (the page calls `sheet.close()`). In sheet mode
the page also attaches the drag pointer handlers to this component's root via
`@pointerdown` etc., and CSS sets `touch-action: none` on the row.

## `RoomSidebarBody.vue`

Purpose: the sidebar content under the tabs.

Props: `panelTab: SidebarTab`, `sheetMode: boolean`, `canMutate: boolean`,
`items: PlaylistSnapshotItem[]`, `playlist: ReturnType<typeof usePlaylist>`,
`share: ReturnType<typeof useLocalShare>`, `users: PresenceUser[]`,
`viewerRole: RoomRole | null`,
`moderation: ReturnType<typeof useParticipantModeration>`.

Emits/exposes: none; no functions.

Template: when `panelTab !== 'watchers'` a flex column with `PlaylistPanel`
(for `playlist`) or `RoomActionLog` (`embedded`, for `logs`). Then
`RoomPresence` when `!sheetMode || panelTab === 'watchers'` — in sheet mode the
viewers have their own tab, elsewhere they always sit below the content.
`RoomPresence` listens `set-role` → `moderation.setRole` and `kick` →
`moderation.kick`.

## `RoomSheetHandle.vue`

Purpose: the bottom sheet's grab handle (dragged through the handlers the page
passes in).

Props: `grab: {pointerdown, pointermove, pointerup, pointercancel}` — event
handlers from `useBottomSheet`. Emits/exposes: none.

Renders `.room-sheet-handle` (`aria-hidden`) with `.room-sheet-grip`, wiring the
four pointer events. CSS hides it outside sheet mode and gives it
`touch-action: none` inside.

## `RoomSheetPill.vue`

Purpose: the footer pill that opens the closed sheet, labelled with the open
tab and its count.

Props: `show: boolean`, `tab: SidebarTab`, `count: number`.
Emits/exposes: none (the page attaches pointer/click handlers on the component
root; they fall through to the wrapper, per the comment).

Computed `label` — `Playlist · N` for playlist, `Logs` for logs, `Watchers`
otherwise.

Template: `.room-sheet-pill-wrap` with a `<transition name="room-sheet-pill">`
around a button shown when `show`. The button has a grip span and the label.
CSS: slide/fade in from below over 200 ms, none under reduced motion.

## `EmbedsPopover.vue`

Purpose: the embeds popover in the sidebar action row: open the player embed,
open the control embed (mutating roles), scan a QR code of the control URL, copy
it.

Props: `roomId: string`, `canMutate: boolean`. Emits/exposes: none.

Children: `Popover`, `Button`, `qr-code` (`qrcode.vue`), icons.

Composables: `useSession()` (login state), `useCopiedFlag()`,
`controlUrlFor(roomId, loggedIn)`.

State/computed:

- `copied`, `setCopied` — 2 s flag.
- `copyFailed = ref(false)`.
- `playerUrl = `${origin}/room/${roomId}/player``.
- `controlUrl = controlUrlFor(roomId, session.status === 'logged-in')` — the
  bare control URL for logged-in users; for anonymous users the same URL with
  `#uid=<uid>&secret=<secret>` in the hash (never sent to the server; read by
  the control page via `useHashIdentity`).

Functions:

- `copyControlUrl(): Promise<void>` — clears `copyFailed`; writes `controlUrl`
  to the clipboard; success `setCopied(true)`, failure `setCopied(false)` and
  `copyFailed = true`.

Template content: "Open in new window" list — a disabled "Room view" row (the
current page), "Player embed" link (`target="_blank" rel="noopener"`), and for
`canMutate` a "Control embed" link. For `canMutate` also: "Control remotely"
text, a white-padded QR code (`render-as="svg"`, size 256, level M) of
`controlUrl`, the copy button (check icon and "Copied" while `copied`), and a
"Copy failed." line.

No REST and no socket frames; opening the links is a navigation.

## `DeleteRoomDialog.vue`

Purpose: the typed-slug deletion confirmation, shared by the room page (owner/
admin) and the admin rooms table.

Props: `slug: string`, `busy: boolean`, `serverError?: string`. Emits:
`close`, `confirm(value: string)`. Exposes: none.

Children: `Dialog`, `Input`, `Button`.

State: `typed = ref('')`. Computed `matches = typed.trim() === slug`.

Functions:

- `onOpenChange(open)` — on close emits `close` (Cancel, overlay, Escape).
- `onConfirm()` — emits `confirm(typed.trim())` only when `matches && !busy`.

Template: always `:open="true"` (the parent mounts it conditionally), title
``Delete room “slug”?``, description warns the playlist and local media go too.
Body: the input (`aria-label="confirm slug"`) and `serverError` in
`.form-error`. Footer: Cancel and "Delete room" ("Deleting..." while busy,
disabled unless the slug matches and not busy).

Network: none itself; the caller sends `DELETE /api/rooms/{id}` with the typed
value and maps the answer (`useRoomDelete`, `AdminRooms`).

## `JoinPasswordPrompt.vue`

Purpose: the join-password form shown when `room:join` was rejected with
`password_required` or `invalid_password`.

Props: `invalid: boolean`. Emits: `submit(password: string)`. Exposes: nothing.

State: `password = ref('')`.

Function `onSubmit()` — returns on an empty value; captures the value, clears
the ref, then emits `submit` (the password is memory-only: not stored, not in
localStorage, not in the URL, per the comment).

Template: form (`aria-label="room password"`) with the message "Wrong password,
try again." or "This room needs a password.", a password input
(`autocomplete="current-password"`) and a "Join room" submit button disabled
while empty. The page answers `submit` with `socket.retryJoin(password)`.

## Local view state owned elsewhere

The sidebar collapsed flag, sheet/panel mode and the sheet drag live in
composables (`useSidebarCollapsed`, `useMobileRoomLayout`, `useBottomSheet`,
`useRoomSidePanel`) documented in
[../../logic/composables-room.md](../logic/composables-room.md). The
components above only render their output.
