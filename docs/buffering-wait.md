# Buffering wait

A viewer whose player stalls used to fall behind silently. The room now waits
for stalled moderators and owners. Guests never hold the room.

## Behaviour

- A viewer with role **owner** or **moderator** that reports `loading` for
  longer than **0.5 s** pauses the room for everyone: `playback.paused` is true
  while the wait runs.
- Every viewer sees a notice on the player: `Waiting for <a>, <b>…`. Names come
  from the viewers strip (display name, then the snapshot name, then the user id).
- The room resumes automatically when no waited-on viewer is loading any more.
  Playback continues from the frozen position.
- **Stall cap:** a viewer's stall is waited on for at most **30 s** of continuous
  loading. After that the room stops waiting for that viewer, resumes, and every
  viewer sees `Stopped waiting for <a> after 30 s` for 8 s.
- **Play anyway** (owner only): the owner's notice has a button that resumes at
  once. It sends the ordinary `playback:play` command. The stalls the wait held
  are waived: they do not restart the wait until the viewer stops loading and
  stalls again. Any owner or moderator play does the same on the server.
- A user **pause** during a wait cancels it. The room stays paused as the user
  left it.
- A **seek** during a wait keeps it. The room stays held at the new position.
- A room the user has paused does not start a wait. Buffering then has no
  effect on playback.
- A drift correction is not sent while the local player is stalled. Without
  this, the seek, stall, drift, seek loop repeats on slow sources. The viewer
  catches up after the stall ends, through normal sync.

## Server state

The state lives in the ephemeral half of the room (Valkey, see
`crates/schema/src/room/split.rs`), next to `playback`.

| Field | Where | Meaning |
| --- | --- | --- |
| `loading`, `loadingSinceMs` | participant presence | `loadingSinceMs` is the server clock when `loading` turned on; `0` when off. A repeated `loading: true` keeps the first stamp. |
| `playback.wait` | playback | `{sinceMs, viewers, capped}`: the room is held for `viewers`; `capped` lists stalls that hit the cap during this wait. Set only while `paused` is true. |
| `playback.waived` | playback | Released stalls, by user id, with the `loadingSinceMs` of the released episode. |
| `playback.stallNotice` | playback | `{userIds, atMs}` set when a wait ended with a viewer capped. |

Constants: `WAIT_THRESHOLD_MS = 500`, `WAIT_CAP_MS = 30_000`
(`crates/realtime/src/room/playback/wait.rs`). The client copies the cap for
its notice text (`web/src/player/buffering-wait.ts`).

The room ticker (every 250 ms, per room with members) runs the evaluation on the
cached state. A tick that would change nothing never writes. A real change is
saved with the compare-and-set update, and the usual `room:control` follows
from the structural revision.

## Action log

- `playback:wait:start`: `{viewers, itemId}`.
- `playback:wait:end`: `{reason, waitedMs, ...}`. `reason` is `resumed`,
  `capped` (with `capped` ids), `released` (Play anyway, with the actor), or
  `cancelled` (pause or an outside unpause).

## Telemetry

- `player.buffer` (info): one event per playback stall start (`waiting` or
  `stalled`), with `item.id-hash` (FNV-1a of the item id) and `room.id`. Counting it per item gives
  buffer events per item.
- The server logs `room buffering wait started` with the item id at info level.

## Client

- `RoomPlayer` reports `buffering` in the local state used by the sync rule.
  `decideSyncAction` sends no seek and no rate catch-up while `buffering` is true.
- `playback.wait` and `playback.stallNotice` ride the `room:control` frame. The
  store builds the notice text (`waitText`), and `RoomPlayer` draws it with the
  owner's "Play anyway" button.

## Limits

- The stall starts when the presence heartbeat reports `loading`, not when the
  media element stalls. Heartbeats are sent on each flip and at least every
  2 s, so the stall start can lag the player by up to one heartbeat.
- The 30 s cap is measured on the server clock from the first `loading` heartbeat.
