# room/settings — `PATCH /api/rooms/{id}/settings`

Files: `crates/realtime/src/room/settings/mod.rs` (205 lines),
`crates/realtime/src/room/settings/validate.rs` (144 lines),
`crates/realtime/src/room/settings/sponsor.rs` (36 lines).

Purpose: validate a settings patch against the caller's role, apply it
all-or-nothing to a clone, persist, rename the slug when asked, and publish.
The API maps `SettingsRefusal` to HTTP statuses.

Owns: `SettingsPatch` / `ValidatedPatch` shapes. Persistence is the
fenced `room_state_update` (CAS) and, for a rename, `store.rooms.rename_room`.

Depends on: `crate::room::state::now_ms`, `bakawatch_schema::room`,
`bakawatch_store::{Store, RenameOutcome}`,
`crate::dispatch::s2c::room_renamed_event`,
`crate::hub::{RoomHub, changes::publish_room_changed}`,
`crate::room::lifecycle::delete::{check_owner, is_site_admin}`,
`crate::room::{display_name, security, settings::sponsor, lifecycle::slugs}`,
`crate::identity::{stored_identity_matches, argon::hash_join_password}`.

---

## room/settings/mod.rs

### Types

| Item | Shape | Notes |
| --- | --- | --- |
| `SettingsPatch` | `Clone, Debug, Default, PartialEq`; fields `join_password: Option<Option<String>>`, `default_role: Option<Option<Role>>`, `youtube_iframe: Option<Option<bool>>`, `display_name: Option<Option<String>>`, `slug: Option<String>`, `sponsor_block: Option<SponsorBlockPatch>` | Tri-state fields: absent = keep, `Some(None)` = clear. `default_role: Some(None)` is refused later. |
| `SettingsRefusal` | `Clone, Copy, Debug, PartialEq, Eq`; `InvalidPayload, Unauthorized, Forbidden, RoomNotFound, SlugTaken, SlugInvalid, Internal` | No `Display` impl; the API renders statuses. |
| `SettingsAttempt<'a, F>` | `struct { room_id: &'a str, patch: SettingsPatch, session_actor: F, anonymous: Option<(&'a str, &'a str)> }` | One request. `session_actor` resolves after the room lookup. |

### Functions

`patch_settings<F>(store: &Store, hub: Option<&RoomHub>, attempt: SettingsAttempt<'_, F>) -> Result<RoomState, SettingsRefusal>`
where `F: Future<Output = Result<Option<Caller>, ()>>`

Order of operations:
1. `store.live.get_state(room_id)`; absent → `RoomNotFound`, error → `Internal`.
2. Await `session_actor` (`Err(())` → `Internal`); a session caller wins,
   otherwise a non-blank anonymous pair, otherwise `Forbidden`.
3. Anonymous callers verify against `store.live.identity_hash`; mismatch →
   `Unauthorized`.
4. `check_owner` (owner flag) and `is_site_admin`.
5. `authorize_and_validate(...)` (no writes yet).
6. `hash_join_change(&patch).await` (argon2 off-thread, before any write).
7. `room_state_update` applies `apply_patch_with(state, &patch, &join)` to the
   record re-read under the CAS (a concurrent edit to other fields is kept).
   A refusal maps through `settings_update_error`.
8. Slug path: `Some(new) if new != room_id` → `rename(...)`; otherwise, with a
   hub, `publish_room_changed` on the stored record.

`rename(store, hub, saved, written, room_id, new) -> Result<RoomState, SettingsRefusal>`
(private). `written` is the record the fenced write just stored:
- `store.rooms.rename_room(room_id, new, now)`:
  - `Renamed(moved)` → publishes `room:renamed(old, new)` on the **old** room
    channel, then `publish_room_changed` on the new room, then
    `hub.room_cache().evict(old)`; returns the moved record.
  - `Taken` → `restore_original`, `SlugTaken`.
  - `NotFound` → `restore_original`, `RoomNotFound`.
  - `Err` → `restore_original`, `Internal`.

`restore_original(store, room_id, saved, written)` (private): a fenced write that
restores `saved` only while the stored revision still equals `written.revision`.
An edit that landed since is kept. A failed rollback logs `warn!` and leaves the
mutated record.

Side effects: one or two fenced CAS writes, one SQL registry rename, up to
three publishes, one cache eviction. Errors: `SettingsRefusal`.

---

## room/settings/validate.rs

### Types

`ValidatedPatch` — `Clone, Debug, PartialEq`; same fields as `SettingsPatch`
with the slug already normalized. Public fields, no methods.

### Functions

| Item | Signature | Behaviour |
| --- | --- | --- |
| `authorize_and_validate` | `fn authorize_and_validate(saved: &RoomState, actor: &Caller, owner: bool, admin: bool, patch: SettingsPatch) -> Result<ValidatedPatch, SettingsRefusal>` | Resolves the role (owner flag → `Owner`, else the participant row, else `Guest`). Per-field authorization, all before any value check: `join_password` owner, `default_role` owner, `youtube_iframe` owner **or** site admin, `display_name` owner/moderator, `sponsor_block` owner. `slug` requires owner **and** an `Account` caller **and** `saved.owner_kind == User` (anonymous owners get `Unauthorized`). Then value checks: empty password string → `InvalidPayload`; `default_role == Some(None)` → `InvalidPayload`; `default_role == Some(Some(Owner))` → `InvalidPayload`; slug trimmed empty → `InvalidPayload`, `normalize_custom_slug` failure → `SlugInvalid`. |
| `hash_join_change` | `async fn hash_join_change(patch: &ValidatedPatch) -> Result<JoinChange, SettingsRefusal>` | Runs before the room write. `None` / `Some(None)` pass through; `Some(Some(pw))` rejects an empty password (`InvalidPayload`), then hashes with `hash_join_password` on the blocking pool (a failure maps to `InvalidPayload`). Returns `JoinChange` (`Some(Some((phc, salt)))` to set, `Some(None)` to clear). |
| `apply_patch_with` | `fn apply_patch_with(state: &mut RoomState, patch: &ValidatedPatch, join: &JoinChange) -> Result<(), SettingsRefusal>` | Sync, so it runs inside a fenced room write. Join change: `Some(None)` → `clear_join_password`; `Some(Some((hash, salt)))` → `apply_join_password`. `default_role` → `set_default_role` (`Err` → `InvalidPayload`). `youtube_iframe` → `set_youtube_iframe`. `display_name` → `set_display_name` (`Err` → `InvalidPayload`). `sponsor_block` → `set_sponsor_block` (its error propagates). Order is fixed, so earlier fields may already be applied to the working copy when a later one refuses. `room_state_update` then returns the refusal (`Mutate`) and writes nothing. |

Side effects: state only. The hashing happens in `hash_join_change`, before this
call. Errors: `SettingsRefusal`.

---

## room/settings/sponsor.rs

| Item | Signature | Behaviour |
| --- | --- | --- |
| `set_sponsor_block` | `fn set_sponsor_block(state: &mut RoomState, patch: &SponsorBlockPatch, now_ms: i64) -> Result<(), SettingsRefusal>` | Rejects any category not in `SPONSOR_CATEGORIES` (`InvalidPayload`) before mutating. Starts from the current settings (or default), applies `enabled` when present and merges `categories`, stores `Some(next)`, stamps `updated_at`. |

Side effects: state only.
