//! The room record split by durability.
//!
//! [`RoomState`] is the engine's working shape. Storage keeps two halves:
//! the durable half (ownership, settings, playlist, roles, admission) in
//! SQL, and the ephemeral half (playback, presence, action log, empty age)
//! in Valkey. [`split`] and [`merge`] convert between
//! the working shape and the two halves, so a field move between them is a
//! compile error at both ends.

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

use crate::room::PresenceFields;
use crate::room::sponsor::SponsorBlockSettings;
use crate::room::{
    ActionLogEntry, Creator, Participant, Playback, PlaylistItem, Role, RoomSecurity, RoomState,
};

/// Durable half: the SQL room row.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DurableRoom {
    pub room_id: String,
    pub owner_id: String,
    pub owner_kind: crate::room::OwnerKind,
    pub owner_updated_at: i64,
    pub creator: Creator,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub youtube_iframe: Option<bool>,
    /// SponsorBlock settings; absent means the defaults.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sponsor_block: Option<SponsorBlockSettings>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(default)]
    pub permanent: bool,
    pub playlist: Vec<PlaylistItem>,
    /// Participant roles, kept apart from presence so a role survives a
    /// restart while the socket does not.
    #[serde(default)]
    pub roles: BTreeMap<String, Role>,
    pub room_security: RoomSecurity,
    pub structural_revision: u64,
    /// Last durable write (unix millis).
    pub updated_at: i64,
}

/// Ephemeral half: the Valkey live record.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EphemeralRoom {
    pub playback: Playback,
    pub generation: u64,
    pub action_log: Vec<ActionLogEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub empty_since_ms: Option<i64>,
    #[serde(default)]
    pub participants: HashMap<String, EphemeralParticipant>,
    /// Last ephemeral write (unix millis) and its monotonic fencing counter.
    pub updated_at: i64,
    #[serde(default)]
    pub revision: u64,
}

/// One participant's ephemeral fields; the role lives in the durable half.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EphemeralParticipant {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    pub connected_at: i64,
    pub presence: PresenceFields,
}

impl EphemeralRoom {
    /// An empty live record for a freshly created room.
    #[must_use]
    pub fn empty(now_ms: i64) -> Self {
        Self {
            playback: Playback::default(),
            generation: 1,
            action_log: Vec::new(),
            empty_since_ms: Some(now_ms),
            participants: HashMap::new(),
            updated_at: now_ms,
            revision: 0,
        }
    }
}

/// Split the working record into its durable and ephemeral halves.
#[must_use]
pub fn split(state: &RoomState) -> (DurableRoom, EphemeralRoom) {
    let roles = state
        .participants
        .iter()
        .map(|(uid, participant)| (uid.clone(), participant.role))
        .collect();
    let participants = state
        .participants
        .iter()
        .map(|(uid, participant)| {
            (
                uid.clone(),
                EphemeralParticipant {
                    username: participant.username.clone(),
                    connected_at: participant.connected_at,
                    presence: participant.presence.clone(),
                },
            )
        })
        .collect();
    (
        DurableRoom {
            room_id: state.room_id.clone(),
            owner_id: state.owner_id.clone(),
            owner_kind: state.owner_kind,
            owner_updated_at: state.owner_updated_at,
            creator: state.creator.clone(),
            youtube_iframe: state.youtube_iframe,
            sponsor_block: state.sponsor_block.clone(),
            display_name: state.display_name.clone(),
            permanent: state.permanent,
            playlist: state.playlist.clone(),
            roles,
            room_security: state.room_security.clone(),
            structural_revision: state.structural_revision,
            updated_at: state.updated_at,
        },
        EphemeralRoom {
            playback: state.playback.clone(),
            generation: state.generation,
            action_log: state.action_log.clone(),
            empty_since_ms: state.empty_since_ms,
            participants,
            updated_at: state.updated_at,
            revision: state.revision,
        },
    )
}

/// Merge the two halves into the working record. Presence rows without a
/// stored role are guests; the durable half is the source of truth for
/// everything it holds.
#[must_use]
pub fn merge(durable: DurableRoom, ephemeral: EphemeralRoom) -> RoomState {
    let mut participants =
        HashMap::with_capacity(ephemeral.participants.len().max(durable.roles.len()));
    for (uid, role) in &durable.roles {
        let transient = ephemeral.participants.get(uid);
        participants.insert(
            uid.clone(),
            Participant {
                role: *role,
                username: transient.and_then(|live| live.username.clone()),
                connected_at: transient.map_or(0, |live| live.connected_at),
                presence: transient
                    .map_or_else(PresenceFields::default, |live| live.presence.clone()),
            },
        );
    }
    for (uid, live) in &ephemeral.participants {
        participants
            .entry(uid.clone())
            .or_insert_with(|| Participant {
                role: Role::Guest,
                username: live.username.clone(),
                connected_at: live.connected_at,
                presence: live.presence.clone(),
            });
    }
    RoomState {
        room_id: durable.room_id,
        owner_id: durable.owner_id,
        owner_kind: durable.owner_kind,
        owner_updated_at: durable.owner_updated_at,
        creator: durable.creator,
        youtube_iframe: durable.youtube_iframe,
        sponsor_block: durable.sponsor_block,
        display_name: durable.display_name,
        permanent: durable.permanent,
        empty_since_ms: ephemeral.empty_since_ms,
        playlist: durable.playlist,
        playback: ephemeral.playback,
        participants,
        action_log: ephemeral.action_log,
        room_security: durable.room_security,
        updated_at: durable.updated_at.max(ephemeral.updated_at),
        generation: ephemeral.generation,
        structural_revision: durable.structural_revision,
        revision: ephemeral.revision,
    }
}
