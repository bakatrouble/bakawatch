//! Room-state publish payload: the JSON the store fans out on each change,
//! and its size cap.

use bakawatch_schema::room::RoomState;

/// Full state rides the pub/sub message only up to this JSON size;
/// bigger rooms publish the revision alone and subscribers fetch with one GET.
pub const STATE_PUBLISH_MAX_BYTES: usize = 64 * 1024;

/// Encode a room-state pub/sub payload for `room:{id}:state`:
/// `{"revision": N, "state": {...} | null}`. The state is inline when its
/// JSON fits [`STATE_PUBLISH_MAX_BYTES`], otherwise `null` (revision only).
/// Pure: this lives here so storage can publish without depending on realtime.
#[must_use]
pub fn state_publish_payload(state: &RoomState) -> String {
    let json = serde_json::to_string(state).unwrap_or_default();
    if json.len() <= STATE_PUBLISH_MAX_BYTES && !json.is_empty() {
        format!(r#"{{"revision":{},"state":{json}}}"#, state.revision)
    } else {
        format!(r#"{{"revision":{},"state":null}}"#, state.revision)
    }
}
