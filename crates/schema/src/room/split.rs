//! The room record split by durability.
//!
//! [`RoomState`] is the engine's working shape. Storage keeps three halves:
//!
//! * [`DurableRoom`]: the SQL room row and its child rows (owner, creator,
//!   settings, join-password record, roles, durable playlist items, and the
//!   empty-since mark the sweeper reads).
//! * [`ResolvedItem`] per playlist item: the resolver output, one Valkey key
//!   per item.
//! * [`EphemeralRoom`]: the Valkey live record (playback, presence, action
//!   log, and its own revision).
//!
//! [`split`] and [`merge`] convert between the working shape and the halves,
//! so a field move between them is a compile error at both ends.

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use crate::room::PresenceFields;
use crate::room::items::{DurableItem, ResolvedItem};
use crate::room::sponsor::SponsorBlockSettings;
use crate::room::{ActionLogEntry, Creator, Playback, Role, RoomSecurity, RoomState};

/// Durable half: the SQL room row and its child rows.
#[derive(Clone, Debug, PartialEq)]
pub struct DurableRoom {
    pub room_id: String,
    pub owner_id: String,
    pub owner_kind: crate::room::OwnerKind,
    pub owner_updated_at: OffsetDateTime,
    pub creator: Creator,
    pub youtube_iframe: Option<bool>,
    /// SponsorBlock settings; `None` means the defaults.
    pub sponsor_block: Option<SponsorBlockSettings>,
    pub display_name: Option<String>,
    pub permanent: bool,
    /// When the room last became empty; `None` while occupied.
    pub empty_since: Option<OffsetDateTime>,
    /// Durable playlist items, in queue order.
    pub playlist: Vec<DurableItem>,
    /// Participant roles, kept apart from presence so a role survives a
    /// restart while the socket does not.
    pub roles: BTreeMap<String, Role>,
    pub room_security: RoomSecurity,
    /// When the room was created.
    pub created_at: OffsetDateTime,
    /// The room instance id (see [`RoomState::instance_id`]).
    pub instance_id: uuid::Uuid,
    /// Last durable write.
    pub updated_at: OffsetDateTime,
}

/// Ephemeral half: the Valkey live record.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EphemeralRoom {
    pub playback: Playback,
    pub generation: u64,
    #[serde(deserialize_with = "crate::room::actionlog::deserialize_action_log")]
    pub action_log: Vec<ActionLogEntry>,
    #[serde(default)]
    pub participants: HashMap<String, EphemeralParticipant>,
    /// Last ephemeral write and its monotonic fencing counter.
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
    #[serde(default)]
    pub revision: u64,
}

/// One participant's ephemeral fields; the role lives in the durable half.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EphemeralParticipant {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub connected_at: OffsetDateTime,
    pub presence: PresenceFields,
}

/// The three projections of one working record.
#[derive(Clone, Debug, PartialEq)]
pub struct SplitRoom {
    pub durable: DurableRoom,
    pub ephemeral: EphemeralRoom,
    /// Resolver output per item id.
    pub resolved: HashMap<String, ResolvedItem>,
}

impl EphemeralRoom {
    /// An empty live record for a freshly created room.
    #[must_use]
    pub fn empty(now: OffsetDateTime) -> Self {
        Self {
            playback: Playback::default(),
            generation: 1,
            action_log: Vec::new(),
            participants: HashMap::new(),
            updated_at: now,
            revision: 0,
        }
    }
}

impl From<&RoomState> for SplitRoom {
    /// Split the working record into its durable, ephemeral, and resolved halves.
    fn from(state: &RoomState) -> Self {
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
        let resolved = state
            .playlist
            .iter()
            .map(|item| (item.id.clone(), ResolvedItem::from(item)))
            .collect();
        SplitRoom {
            durable: DurableRoom {
                room_id: state.room_id.clone(),
                owner_id: state.owner_id.clone(),
                owner_kind: state.owner_kind,
                owner_updated_at: state.owner_updated_at,
                creator: state.creator.clone(),
                youtube_iframe: state.youtube_iframe,
                sponsor_block: state.sponsor_block.clone(),
                display_name: state.display_name.clone(),
                permanent: state.permanent,
                empty_since: state.empty_since,
                playlist: state.playlist.iter().map(DurableItem::from).collect(),
                roles,
                room_security: state.room_security.clone(),
                created_at: state.created_at,
                instance_id: state.instance_id,
                updated_at: state.updated_at,
            },
            ephemeral: EphemeralRoom {
                playback: state.playback.clone(),
                generation: state.generation,
                action_log: state.action_log.clone(),
                participants,
                updated_at: state.updated_at,
                revision: state.revision,
            },
            resolved,
        }
    }
}
