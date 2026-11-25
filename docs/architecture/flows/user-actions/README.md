# User actions: end-to-end flows

Every action a person can take in the web app, traced from the element they
touch through the frontend, the wire, the backend handler chain, the store
writes, the fan-out, and back into every client's UI.

Scope: `web/src/pages/**`, `web/src/components/**`, `web/src/composables/**`,
`web/src/stores/**`, `web/src/realtime/**`, `web/src/api/**`, and the backend
they reach (`crates/ws`, `crates/api`, `crates/realtime`, `crates/schema`,
`crates/store`, `crates/auth`, `crates/media`). Tests are out of scope and
were only consulted to confirm behaviour.

## Files

| File | Actions documented |
| --- | --- |
| [01-room-entry.md](01-room-entry.md) | app load and session, open a room and join, create random, create custom slug, join existing, join with password, other join rejections, reconnect and slug re-join, leave, kicked, room deleted, room-not-found mid-use, player/embed/control surfaces |
| [02-playback.md](02-playback.md) | play/pause (room and control surface), seek (slider, keys, gestures), live seek preview, rate change (synced and local-only), video loop (no UI), buffering wait and "Play anyway", SponsorBlock skip/cancel/undo/manual skip, end of media, autoplay recovery, local volume/mute/fullscreen/PiP/captions, playback errors |
| [03-playlist.md](03-playlist.md) | add URL, preview a playlist link, import entries, share a local file (+ viewer read path), share an ABR set, drag reorder, remove, retry, skip, re-add and advance, resolver follow-ups, server-supported actions with no UI, error surface |
| [04-presence-and-cursor.md](04-presence-and-cursor.md) | automatic presence heartbeat and viewers strip, shared pointer, stream/quality choice, captions on/off and track choice, audio track choice, how presence and preferences render, moderation menu entry points |
| [05-settings-and-moderation.md](05-settings-and-moderation.md) | room display name, slug rename, join password set/clear, default join role, YouTube player, SponsorBlock settings, participant role change, kick, delete entry point |
| [06-account-and-auth.md](06-account-and-auth.md) | register, local login, OIDC login, logout, OIDC link/unlink, add/change password, account display name, account deletion, which identity a join uses |
| [07-admin-and-listing.md](07-admin-and-listing.md) | My rooms, admin users (role/disabled), admin rooms and delete, landing media check, docs routes, header/sidebar clipboard and layout actions, device settings dialog |

## Action index

Grouped by area; each entry names the action and the section that documents
it (file links above).

**Room entry and session (01):** app load and session; open a room and join;
create a random room; create a custom-slug room; join an existing room; join a
password-protected room; join rejections (create forbidden, custom slug,
taken, invalid, identity, rate limited); reconnect and rename re-join; leave;
kicked; room deleted; room not found mid-use; player/embed/control surfaces.

**Playback (02):** play/pause from the room player; play/pause from the
control surface; seek with the slider; seek with keys, gestures and centre
buttons; live seek preview; rate change from the control surface; rate change
from the in-room Speed row (local); video loop (server-only); buffering wait
and "Play anyway"; SponsorBlock auto-skip, Cancel, Undo and manual skip; end
of media; autoplay blocked; volume/mute/fullscreen/PiP/cast/captions
toggles; subtitle style; error dismissal.

**Playlist and media (03):** add a single URL; preview a playlist link;
import selected entries; share a local file; share an ABR set; drag to
reorder; remove; retry; skip; re-add and advance; resolver follow-ups;
unwired server actions.

**Presence and pointer (04):** presence heartbeat; viewers strip; shared
pointer; stream/quality choice; captions on/off and track; audio track; how
presence and preferences render; moderation menu.

**Settings and moderation (05):** room display name; slug rename; join
password set/clear; default join role; YouTube player; SponsorBlock settings;
participant role change; kick; delete-room entry point.

**Account and auth (06):** register; local login; OIDC login; logout; OIDC
link/unlink; add/change password; account display name; account deletion;
identity resolution on join.

**Admin, listings and local UI (07):** My rooms; admin user role/disabled;
admin room list and delete; landing media check; docs routes; copy room link
and control URL, embeds and QR; panel/tab/sheet controls; device settings
dialog.

## How the actions group

```mermaid
flowchart LR
    A["Room entry and session"] --> B["Playback"]
    A --> C["Playlist and media"]
    A --> D["Presence and pointer"]
    A --> E["Settings and moderation"]
    A --> F["Account and auth"]
    E --> G["Admin and listings"]
    F --> G
    B --> C
```

- **Socket-only:** playback commands, seek preview, presence, cursor,
  viewer preferences, playlist preview, playlist advance, local-media relay.
- **HTTP-only:** auth and account, room settings, role/kick, room delete,
  playlist mutations and import, my rooms, admin, media check.
- **Mixed:** sharing a local file (REST add then WS ready + WS range relay),
  room entry (HTTP `/api/me` then WS join), room rename (HTTP PATCH then WS
  notices).

## Conventions used in these documents

- **No test ids.** The web app sets no `data-testid` attributes; elements are
  named by visible text, `aria-label`, `title`, or component.
- **Roles.** `owner` / `moderator` / `guest` come from the room record. The
  server gate (`crates/realtime/src/room/gate.rs`) is authoritative; the UI
  hides or disables controls for guests but the server re-checks every
  mutation.
- **Snapshot is the source of truth.** After a mutation the server fans out
  `room:snapshot`; playlist rows, the action log, participants and most room
  settings re-render from it. HTTP answer bodies are usually ignored by the
  client (the notable exceptions are the import outcome and the settings
  snapshot, which are merged for immediate feedback).
- **Message and endpoint names** are written inline, so an action can be
  followed without the cross-reference documents.

## Cross-references

The per-message and per-endpoint detail lives in sibling folders. These were
present when this folder was written:

- WebSocket transport and every C2S/S2C message:
  [../ws/README.md](../ws/README.md) —
  [01-transport.md](../ws/01-transport.md),
  [02-client-room.md](../ws/02-client-room.md),
  [03-client-playback.md](../ws/03-client-playback.md),
  [04-client-playlist.md](../ws/04-client-playlist.md),
  [05-client-presence.md](../ws/05-client-presence.md),
  [06-client-local-media.md](../ws/06-client-local-media.md),
  [07-server-state.md](../ws/07-server-state.md),
  [08-server-notices.md](../ws/08-server-notices.md),
  [09-server-media.md](../ws/09-server-media.md),
  [10-web-client.md](../ws/10-web-client.md).
- HTTP routes, middleware, and the web callers:
  [../http/README.md](../http/README.md) —
  [router-and-layers.md](../http/router-and-layers.md),
  [auth-account.md](../http/auth-account.md),
  [oidc.md](../http/oidc.md),
  [admin-and-listings.md](../http/admin-and-listings.md),
  [rooms.md](../http/rooms.md),
  [playlist.md](../http/playlist.md),
  [media.md](../http/media.md),
  [system-and-websocket.md](../http/system-and-websocket.md).
- Module-level reference: `docs/architecture/web/` (components, logic,
  stores), `docs/architecture/rust/` (api, auth, realtime, store, media).
- Shared background: `docs/buffering-wait.md`, `docs/data-model.md`,
  `docs/configuration.md`.

## Notable behaviours and gaps found while tracing

These are facts from the code, not opinions:

1. **The in-room Speed row is local-only.** The player skin changes the media
   element's rate but sends no `playback:rate`; the next sync tick restores the
   room rate. Only `/room/:id/control` sends `playback:rate`.
2. **`playback:loop:video` has no UI.** The server implements it; nothing in
   `web/src` sends it.
3. **Playlist item write-backs have no UI.** `playlist:item:error`,
   `:duration`, and `:title` are implemented server-side and never sent by the
   web app.
4. **`playlist:select` cannot succeed.** The server always refuses it with
   `selection_locked`; row clicks are not wired.
5. **`playlist` rename has no control.** `POST/PATCH` route and
   `usePlaylist.renameItem` exist, but no element calls them.
6. **`initialMediaUrl` is parsed and dropped.** The embed page's `?media=`
   seed reaches `RoomJoinMessage`/`JoinPayload`, but no join-flow code reads
   it, so it creates no playlist item.
7. **Embed-only join reasons are unreachable.** `Embed.vue` handles
   `media_unsupported` / `media_url_unsupported`; the backend emits neither.
8. **Two presence-batch sources.** A `participant:update` fans out a batch
   immediately, and the per-room ticker emits one every 250 ms.
9. **Two room:control shapes.** The join/ticker shape carries `roomId, state`;
   the playback-mutation shape carries `generation, position, updatedAt,
   serverWallNowMs`. The browser's envelope flattener hoists both into the
   same flat fields (`paused`, `positionMs`, `playbackRate`, …).
10. **A client-picked slug is a creation request only when the room is
    missing.** An anonymous caller asking for a missing slug gets
    `custom_slug_requires_login` even if the slug looks like a dead room.
11. **Identity is bound at join.** Logging in or out does not change an open
    socket's `user_id`/`role`; the next `room:join` picks the new identity.
    The one live role update is the targeted `session:capabilities` after a
    role change.
12. **Room deletion is REST in this app.** The WS `room:delete` handler exists
    and is owner-only, but no UI sends it.
