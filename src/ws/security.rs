//! Room-security mutations over WS (`PLAN.md` §2.3, §2.4).
//!
//! C2S `room:password:set {password}`, `room:password:clear {}`,
//! `room:default-role:set {role}`, `room:youtube-iframe:set {enabled?}`,
//! and `participant:role:update
//! {userId, role}` are owner-only (gated in
//! [`crate::realtime::gate`] before this handler runs; the handler re-checks
//! the caller's role below). The handler applies
//! the pure [`crate::realtime::room_security`] mutation, persists the room,
//! and fans out `room:snapshot` plus `room:admission:changed` (built by
//! [`crate::realtime::dispatch::s2c::admission_changed_event`], carrying the
//! post-change `admissionVersion`) to the whole room. Success answers nothing
//! directly — like playback, the sender learns the new state through the
//! fan-out. Bad input nacks `invalid_payload`; unknown rooms nack
//! `room_not_found`; a role target that is not a participant nacks
//! `target_not_in_room`; editing the owner's own entry nacks
//! `cannot_change_owner`.

use serde_json::Value;
use tokio::sync::mpsc;

use super::{
    FanoutEvent, RoomBackend, WsState,
    inbound::{InboundEnvelope, SocketState},
};
use crate::realtime::argon::set_join_password_async;
use crate::realtime::dispatch::router::error_event;
use crate::realtime::dispatch::s2c::admission_changed_event;
use crate::realtime::dispatch::snapshot::build_snapshot_value;
use crate::realtime::state::{Role, RoomState, now_ms};
use crate::realtime::{
    ParticipantRoleError, clear_join_password, set_default_role, set_participant_role,
    set_youtube_iframe,
};

/// `room:error` code when the role target is not a participant.
pub const TARGET_NOT_IN_ROOM_CODE: &str = "target_not_in_room";
/// `room:error` code when the role target is the room owner itself.
pub const CANNOT_CHANGE_OWNER_CODE: &str = "cannot_change_owner";

/// Apply one security op to an in-memory room state. `Err(code)` is the
/// `room:error` code to nack: `invalid_payload` for an unknown message,
/// missing/bad field, empty password, `owner` as the default role, or an
/// unknown role value; `target_not_in_room` for a non-participant role
/// target; `cannot_change_owner` for the owner's own entry. Password hashing
/// runs on the blocking pool; a blocking failure nacks (fail closed).
async fn apply_security_op(
    state: &mut RoomState,
    msg_type: &str,
    payload: &Value,
    now: i64,
) -> Result<(), &'static str> {
    match msg_type {
        "room:password:set" => {
            let password = payload
                .get("password")
                .and_then(Value::as_str)
                .ok_or("invalid_payload")?;
            set_join_password_async(state, password, now)
                .await
                .map_err(|_| "invalid_payload")
        }
        "room:password:clear" => {
            clear_join_password(state, now);
            Ok(())
        }
        "room:default-role:set" => {
            let role: Role = payload
                .get("role")
                .cloned()
                .ok_or("invalid_payload")
                .and_then(|v| serde_json::from_value(v).map_err(|_| "invalid_payload"))?;
            set_default_role(state, role, now).map_err(|_| "invalid_payload")
        }
        "room:youtube-iframe:set" => {
            // `enabled: true/false` pins the room; absent or null clears
            // back to the `YOUTUBE_IFRAME_DEFAULT` server setting.
            let enabled = match payload.get("enabled") {
                None | Some(Value::Null) => None,
                Some(Value::Bool(on)) => Some(*on),
                Some(_) => return Err("invalid_payload"),
            };
            set_youtube_iframe(state, enabled, now);
            Ok(())
        }
        "participant:role:update" => {
            let target_id = payload
                .get("userId")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or("invalid_payload")?;
            let role: Role = payload
                .get("role")
                .cloned()
                .ok_or("invalid_payload")
                .and_then(|v| serde_json::from_value(v).map_err(|_| "invalid_payload"))?;
            set_participant_role(state, target_id, role, now).map_err(|e| match e {
                ParticipantRoleError::UnknownParticipant => TARGET_NOT_IN_ROOM_CODE,
                ParticipantRoleError::CannotChangeOwner => CANNOT_CHANGE_OWNER_CODE,
            })
        }
        _ => Err("invalid_payload"),
    }
}

/// Fan out the post-change snapshot plus the admission notice. The
/// snapshot carries the effective YouTube IFrame value (resolved against
/// the server default); the admission notice version only moves for
/// admission changes (passwords, default role).
fn publish_security_changed(state: &WsState, room: &str, room_state: &RoomState) {
    state.fanout().publish(FanoutEvent::room(
        room,
        build_snapshot_value(room_state, state.serve_config().youtube_iframe_default),
    ));
    state
        .fanout()
        .publish(FanoutEvent::room(room, admission_changed_event(room_state)));
}

async fn nack(out_tx: &mpsc::Sender<axum::extract::ws::Message>, code: &str) -> bool {
    use axum::extract::ws::Message;
    out_tx
        .try_send(Message::Text(error_event(code, None).to_string().into()))
        .is_ok()
}

/// Run a `room:password:set`, `room:password:clear`,
/// `room:default-role:set`, `room:youtube-iframe:set`, or
/// `participant:role:update` command: apply,
/// persist, and fan out `room:snapshot` + `room:admission:changed` to the
/// room.
pub async fn handle_room_security(
    state: &WsState,
    out_tx: &mpsc::Sender<axum::extract::ws::Message>,
    sock: &mut SocketState,
    envelope: &InboundEnvelope,
    site_admin: bool,
) -> bool {
    let room = envelope
        .fields
        .get("roomId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| sock.rooms.iter().next().cloned());
    let Some(room) = room else {
        return nack(out_tx, "invalid_payload").await;
    };
    // Defense in depth: the dispatch gate already restricts these ops to
    // the owner, but the handler re-checks the caller's room role so a
    // direct call can never mutate.
    // The YouTube iframe setting is also open to site admins (room settings,
    // not room membership); everything else in this handler is owner-only.
    let admin_setting = site_admin && envelope.msg_type == "room:youtube-iframe:set";
    if sock.role != Role::Owner && !admin_setting {
        return nack(out_tx, crate::realtime::gate::UNAUTHORIZED_CODE).await;
    }
    let payload = envelope.payload();
    let now = now_ms();
    match state.backend() {
        RoomBackend::Fake(fake) => {
            let mut guard = fake.lock().await;
            let Some(room_state) = guard.rooms.get_mut(&room) else {
                return nack(out_tx, "room_not_found").await;
            };
            if let Err(code) =
                apply_security_op(room_state, &envelope.msg_type, &payload, now).await
            {
                return nack(out_tx, code).await;
            }
            publish_security_changed(state, &room, room_state);
            guard.commit_fake_write(&room);
            true
        }
        RoomBackend::Live(store) => {
            let mut room_state = match store.get_room_state(&room).await {
                Ok(Some(saved)) => saved,
                Ok(None) => return nack(out_tx, "room_not_found").await,
                Err(_) => return nack(out_tx, "internal").await,
            };
            if let Err(code) =
                apply_security_op(&mut room_state, &envelope.msg_type, &payload, now).await
            {
                return nack(out_tx, code).await;
            }
            if store.put_room_state(&room_state).await.is_err() {
                return nack(out_tx, "internal").await;
            }
            publish_security_changed(state, &room, &room_state);
            true
        }
        RoomBackend::Disabled => nack(out_tx, "internal").await,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use serde_json::json;
    use tokio::sync::broadcast;

    use super::*;
    use crate::realtime::dispatch::join::SessionKind;
    use crate::realtime::state::{OwnerKind, Participant, add_participant, create_room_state};
    use crate::ws::{FanoutEvent, dispatch_inbound_envelope};

    fn owner_sock() -> SocketState {
        let mut sock = SocketState::new(1);
        sock.rooms.insert("room-1".to_owned());
        sock.user_id = Some("owner-1".to_owned());
        sock.session_kind = SessionKind::Room;
        sock.role = Role::Owner;
        sock
    }

    fn guest_sock() -> SocketState {
        let mut sock = SocketState::new(2);
        sock.rooms.insert("room-1".to_owned());
        sock.user_id = Some("guest-1".to_owned());
        sock.session_kind = SessionKind::Room;
        sock.role = Role::Guest;
        sock
    }

    /// Seed one owner-held room; returns its `admissionVersion`.
    async fn seed_room(state: &WsState) -> u64 {
        let mut room = create_room_state("room-1", "owner-1", OwnerKind::User, 100);
        add_participant(
            &mut room,
            "owner-1",
            Participant::new(Role::Owner, 100),
            100,
        );
        let version = room.room_security.admission_version;
        if let RoomBackend::Fake(fake) = state.backend() {
            fake.lock().await.rooms.insert("room-1".to_owned(), room);
        } else {
            panic!("tests run on the fake backend");
        }
        version
    }

    fn envelope(msg_type: &str, fields: Value) -> InboundEnvelope {
        InboundEnvelope {
            msg_type: msg_type.to_owned(),
            request_id: None,
            source_user_id: None,
            fields: fields
                .as_object()
                .expect("object fields")
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect::<HashMap<String, Value>>(),
        }
    }

    fn drain(rx: &mut broadcast::Receiver<FanoutEvent>) -> Vec<FanoutEvent> {
        let mut out = Vec::new();
        while let Ok(event) = rx.try_recv() {
            out.push(event);
        }
        out
    }

    fn admission_events(events: &[FanoutEvent]) -> Vec<&Value> {
        events
            .iter()
            .map(|e| &e.value)
            .filter(|v| v["type"].as_str() == Some("room:admission:changed"))
            .collect()
    }

    #[tokio::test]
    async fn password_set_emits_one_admission_changed_with_new_version() {
        let state = WsState::new();
        let before = seed_room(&state).await;
        let mut rx = state.subscribe();
        let (out_tx, _out_rx) = mpsc::channel(16);
        let mut sock = owner_sock();

        let ok = dispatch_inbound_envelope(
            &state,
            &out_tx,
            &mut sock,
            &None,
            envelope(
                "room:password:set",
                json!({"roomId": "room-1", "password": "s3cret-pw"}),
            ),
        )
        .await;
        assert!(ok);
        let events = drain(&mut rx);
        let changed = admission_events(&events);
        assert_eq!(changed.len(), 1, "exactly one admission notice");
        assert_eq!(changed[0]["payload"]["admissionVersion"], before + 1);
        assert_eq!(changed[0]["payload"]["joinPasswordEnabled"], true);
    }

    #[tokio::test]
    async fn password_clear_emits_one_admission_changed_with_new_version() {
        let state = WsState::new();
        seed_room(&state).await;
        let (out_tx, _out_rx) = mpsc::channel(16);
        let mut sock = owner_sock();
        // Set first so the clear flips state; drop its fan-out.
        let mut rx = state.subscribe();
        dispatch_inbound_envelope(
            &state,
            &out_tx,
            &mut sock,
            &None,
            envelope(
                "room:password:set",
                json!({"roomId": "room-1", "password": "s3cret-pw"}),
            ),
        )
        .await;
        let version_after_set = if let RoomBackend::Fake(fake) = state.backend() {
            fake.lock()
                .await
                .rooms
                .get("room-1")
                .expect("room")
                .room_security
                .admission_version
        } else {
            panic!("tests run on the fake backend");
        };
        drain(&mut rx);

        let ok = dispatch_inbound_envelope(
            &state,
            &out_tx,
            &mut sock,
            &None,
            envelope("room:password:clear", json!({"roomId": "room-1"})),
        )
        .await;
        assert!(ok);
        let events = drain(&mut rx);
        let changed = admission_events(&events);
        assert_eq!(changed.len(), 1, "exactly one admission notice");
        assert_eq!(
            changed[0]["payload"]["admissionVersion"],
            version_after_set + 1
        );
        assert_eq!(changed[0]["payload"]["joinPasswordEnabled"], false);
    }

    #[tokio::test]
    async fn default_role_change_emits_one_admission_changed_with_new_version() {
        let state = WsState::new();
        let before = seed_room(&state).await;
        let mut rx = state.subscribe();
        let (out_tx, _out_rx) = mpsc::channel(16);
        let mut sock = owner_sock();

        let ok = dispatch_inbound_envelope(
            &state,
            &out_tx,
            &mut sock,
            &None,
            envelope(
                "room:default-role:set",
                json!({"roomId": "room-1", "role": "moderator"}),
            ),
        )
        .await;
        assert!(ok);
        let events = drain(&mut rx);
        let changed = admission_events(&events);
        assert_eq!(changed.len(), 1, "exactly one admission notice");
        assert_eq!(changed[0]["payload"]["admissionVersion"], before + 1);
        assert_eq!(changed[0]["payload"]["defaultJoinRole"], "moderator");
    }

    #[tokio::test]
    async fn youtube_iframe_set_updates_snapshot_effective() {
        use crate::realtime::state::youtube_iframe_effective;

        let state = WsState::new();
        seed_room(&state).await;
        let (out_tx, _out_rx) = mpsc::channel(16);
        let mut sock = owner_sock();

        let ok = dispatch_inbound_envelope(
            &state,
            &out_tx,
            &mut sock,
            &None,
            envelope(
                "room:youtube-iframe:set",
                json!({"roomId": "room-1", "enabled": true}),
            ),
        )
        .await;
        assert!(ok);
        if let RoomBackend::Fake(fake) = state.backend() {
            let guard = fake.lock().await;
            let room = guard.rooms.get("room-1").expect("room");
            assert_eq!(room.youtube_iframe, Some(true));
            assert!(youtube_iframe_effective(room, false));
        } else {
            panic!("tests run on the fake backend");
        }
        // Clearing (absent `enabled`) falls back to the server default, and
        // the snapshot fan-out carries both the effective value and the
        // override.
        let mut rx = state.subscribe();
        let ok = dispatch_inbound_envelope(
            &state,
            &out_tx,
            &mut sock,
            &None,
            envelope("room:youtube-iframe:set", json!({"roomId": "room-1"})),
        )
        .await;
        assert!(ok);
        if let RoomBackend::Fake(fake) = state.backend() {
            let guard = fake.lock().await;
            let room = guard.rooms.get("room-1").expect("room");
            assert_eq!(room.youtube_iframe, None);
            assert!(!youtube_iframe_effective(room, false));
        } else {
            panic!("tests run on the fake backend");
        }
        let events = drain(&mut rx);
        let snapshot = events
            .iter()
            .map(|e| &e.value)
            .find(|v| v["type"].as_str() == Some("room:snapshot"))
            .expect("snapshot fan-out");
        assert_eq!(snapshot["payload"]["youtubeIframe"], false);
        assert!(snapshot["payload"]["youtubeIframeOverride"].is_null());
    }

    #[tokio::test]
    async fn youtube_iframe_set_rejects_bad_enabled() {
        let state = WsState::new();
        seed_room(&state).await;
        let (out_tx, mut out_rx) = mpsc::channel(16);
        let mut sock = owner_sock();

        let ok = dispatch_inbound_envelope(
            &state,
            &out_tx,
            &mut sock,
            &None,
            envelope(
                "room:youtube-iframe:set",
                json!({"roomId": "room-1", "enabled": "yes"}),
            ),
        )
        .await;
        assert!(ok, "the nack itself sends fine");
        let reply = out_rx.try_recv().expect("sender gets the nack");
        let text = reply.to_text().expect("text frame");
        let event: Value = serde_json::from_str(text).expect("error event");
        assert_eq!(event["type"], "room:error");
        assert_eq!(event["payload"]["code"], "invalid_payload");
    }

    #[tokio::test]
    async fn youtube_iframe_set_by_non_owner_emits_nothing() {
        let state = WsState::new();
        seed_room(&state).await;
        let mut rx = state.subscribe();
        let (out_tx, mut out_rx) = mpsc::channel(16);
        let mut sock = guest_sock();

        let ok = dispatch_inbound_envelope(
            &state,
            &out_tx,
            &mut sock,
            &None,
            envelope(
                "room:youtube-iframe:set",
                json!({"roomId": "room-1", "enabled": true}),
            ),
        )
        .await;
        assert!(ok, "the nack itself sends fine");
        assert!(
            drain(&mut rx).is_empty(),
            "rejected change fans out nothing"
        );
        let reply = out_rx.try_recv().expect("sender gets the nack");
        let text = reply.to_text().expect("text frame");
        let event: Value = serde_json::from_str(text).expect("error event");
        assert_eq!(event["type"], "room:error");
        assert_eq!(event["payload"]["code"], "unauthorized");
        if let RoomBackend::Fake(fake) = state.backend() {
            let guard = fake.lock().await;
            assert_eq!(
                guard.rooms.get("room-1").expect("room").youtube_iframe,
                None
            );
        } else {
            panic!("tests run on the fake backend");
        }
    }

    #[tokio::test]
    async fn rejected_change_by_non_owner_emits_nothing() {
        let state = WsState::new();
        seed_room(&state).await;
        let mut rx = state.subscribe();
        let (out_tx, mut out_rx) = mpsc::channel(16);
        let mut sock = guest_sock();

        let ok = dispatch_inbound_envelope(
            &state,
            &out_tx,
            &mut sock,
            &None,
            envelope(
                "room:password:set",
                json!({"roomId": "room-1", "password": "nope"}),
            ),
        )
        .await;
        assert!(ok, "the nack itself sends fine");
        assert!(
            drain(&mut rx).is_empty(),
            "rejected change fans out nothing"
        );
        let reply = out_rx.try_recv().expect("sender gets the nack");
        let text = reply.to_text().expect("text frame");
        let event: Value = serde_json::from_str(text).expect("error event");
        assert_eq!(event["type"], "room:error");
        assert_eq!(event["payload"]["code"], "unauthorized");
    }
}
