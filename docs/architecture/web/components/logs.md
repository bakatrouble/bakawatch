# Room action-log components

Source: `web/src/components/logs/LogList.vue`,
`web/src/components/logs/LogPanel.vue`,
`web/src/components/logs/RoomActionLog.vue`.

Supporting logic: `web/src/composables/useActionLog.ts` (controller),
`actionLogParse.ts` (entry shape + time label), `actionLogLabel.ts`
(`describeAction`). The log is read-only; no component here sends a mutation.

Data source: `stores/room.ts` parses `frame.actionLog` from every
`room:snapshot` into `actionLogEntries` (newest first, keyed
`roomId:at:index`). Each row is the parser's known/unknown union: a known
action carries its typed `payload` (the same shape the Rust
`ActionLogDetail` enum has), an unknown code keeps the raw payload. The
`error` line is read from the typed payload (`playlist.resolve` /
`playlist.item_error`). `useActionLog()` exposes the ref as `entries`, so a
panel mounted later shows the log immediately rather than waiting for the next
snapshot.

## `LogList.vue`

Purpose: the list itself — one row per entry with local time, actor, action
text, and the error when set.

Props: `entries: ActionLogEntry[]`. Emits/exposes: none. Children: none.

Helpers: `describeAction` (`composables/actionLogLabel`), `formatLogTime`
(`composables/useActionLog`, re-exported from `actionLogParse`).

Function:

- `actorLabel(entry)` — `actorUsername`, else `actorUserId`, else `'System'`.

Template: `<ul class="log-list">` when there are entries, each `<li>` with:

- `formatLogTime(entry.at)` — `HH:MM:SS` in the browser's local timezone from
  the entry's RFC 3339 instant, mono, muted, `shrink-0`.
- actor label — truncated to at most 8 rem, `title` = full label.
- `describeAction(entry)` — the English line, `title` = the raw action code.
- `entry.error` in a second line, destructive colour, when present.

Empty state: the paragraph "No log entries yet.".

Styles: `.log-list` is a scrollable flex column (`overflow-y-auto`, gaps 0.25
rem); each item is a rounded bordered box with `bg-muted/40`.

No interactions; no network.

## `LogPanel.vue`

Purpose: the panel wrapper around `LogList` that also states the count.

Props: `controller: ActionLogController` (from `useActionLog()`),
`embedded?: boolean`. Emits/exposes: none. Children: `LogList`.

Template: `section[aria-label="action log"]` in a flex column; when not
`embedded`, a muted line "`N actions`" above the list; then
`LogList :entries="controller.entries.value"`.

`embedded` is used by the sidebar's Logs tab, which already has a tab label and
does not need the count line.

## `RoomActionLog.vue`

Purpose: the self-contained section — owns the `useActionLog` controller and
renders the collapsible wrapper (or the bare embedded panel in the sidebar).

Props: `defaultOpen?: boolean`, `embedded?: boolean`. Emits/exposes: none.

Children: `LogPanel`.

State: `const log = useActionLog()`, `open = ref(props.defaultOpen ?? false)`.

Template:

- `embedded` → `LogPanel` directly (`class="min-h-0 flex-1"`, `embedded`), no
  header and no toggle.
- otherwise a `section[aria-label="action log section"]` with a toggle button
  (`aria-expanded=open`) containing the heading "Action log (N)" and the text
  "Hide"/"Show". Clicking flips `open`; the `LogPanel` renders only while
  `open`.

The toggle button takes the full width, with the heading on the left and the
show/hide hint on the right (`.room-action-log-toggle`).

## Behaviour summary

| State | Where it comes from | Who reads it |
| --- | --- | --- |
| Entries | `room:snapshot` → `room store.actionLogEntries` | `useActionLog` → `LogPanel` → `LogList` |
| Expanded flag | local `open` in `RoomActionLog` | the section template |
| Count | `log.entries.value.length` | heading and the non-embedded count line |

Nothing in these components filters, paginates or mutates the log; the server
caps its length (`REALTIME__ROOM_ACTION_LOG_LIMIT` per the parser comment).
