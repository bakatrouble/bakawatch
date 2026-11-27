//! Room state: the record every room carries, with the small value types it
//! nests (roles, owner kind, playlist items, playback, participants, the
//! action-log entry, and the join-password record). Pure data and the
//! constructors that keep it well formed; the rules that change a room live
//! in `bakawatch-realtime` (rules) and `bakawatch-store` (publish and slugs).

use std::collections::HashMap;

use serde::{Deserialize, Deserializer, Serialize};
use time::OffsetDateTime;

use super::action_detail::ActionLogDetail;
use super::items::ResolvedItem;
use super::playback::Playback;
use super::playlist::PlaylistItem;
use super::presence::PresenceFields;
use super::split::{DurableRoom, EphemeralRoom};
use super::sponsor::SponsorBlockSettings;
use crate::instant::from_unix_millis;

#[cfg(feature = "sea-orm")]
use sea_orm::{DeriveActiveEnum, EnumIter};

/// Who owns a room: a logged-in user id, or an anonymous `userId` identity.
/// @openapi
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "sea-orm", derive(EnumIter, DeriveActiveEnum))]
#[cfg_attr(
    feature = "sea-orm",
    sea_orm(
        rs_type = "String",
        rename_all = "lowercase",
        db_type = "String(sea_orm::sea_query::StringLen::None)"
    )
)]
#[serde(rename_all = "lowercase")]
pub enum OwnerKind {
    /// Logged-in owner (local account or OIDC-linked user id).
    #[default]
    User,
    /// Anonymous owner (browser-kept `userId + userSecret` pair).
    Anonymous,
}

/// Room role: owner/moderator may mutate, guest may not; security ops stay owner-only.
/// @openapi
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "sea-orm", derive(EnumIter, DeriveActiveEnum))]
#[cfg_attr(
    feature = "sea-orm",
    sea_orm(
        rs_type = "String",
        rename_all = "lowercase",
        db_type = "String(sea_orm::sea_query::StringLen::None)"
    )
)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Owner,
    Moderator,
    #[default]
    Guest,
}

/// Audit record of who created the room (stable across ownership transfers).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Creator {
    pub id: String,
    pub kind: OwnerKind,
}

/// Buffering wait: the room is held paused while a moderator or owner stalls.
/// Set only while `paused` is true; cleared on resume, play, or pause.
/// @openapi
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackWait {
    /// Server clock (ms) when the room started waiting.
    pub since_ms: i64,
    /// User ids the room is waiting for right now, sorted.
    pub viewers: Vec<String>,
    /// User ids whose stall hit the cap during this wait, sorted.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub capped: Vec<String>,
}

/// Notice that a wait ended with viewers still stalled past the cap.
/// @openapi
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StallNotice {
    /// User ids the room stopped waiting for.
    pub user_ids: Vec<String>,
    /// Server clock (ms) when the wait ended.
    pub at_ms: i64,
}

/// One entry in the room's `participants` map (keyed by user id).
/// @openapi
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Participant {
    pub role: Role,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    /// Join time; decides prune succession order.
    #[serde(with = "time::serde::rfc3339")]
    pub connected_at: OffsetDateTime,
    /// Presence write-back, flattened so snapshots keep the flat participant shape.
    #[serde(default, flatten)]
    pub presence: PresenceFields,
}

impl Participant {
    #[must_use]
    pub fn new(role: Role, connected_at: OffsetDateTime) -> Self {
        Self {
            role,
            username: None,
            connected_at,
            presence: PresenceFields::default(),
        }
    }
}

/// One action-log entry (no chat; filters only).
/// @openapi
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionLogEntry {
    pub action: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor_id: Option<String>,
    /// When the entry was recorded.
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<ActionLogDetail>,
}

impl ActionLogEntry {
    /// An entry without a detail (a code this version does not model).
    #[must_use]
    pub fn new(action: &str, actor_id: Option<&str>, at: OffsetDateTime) -> Self {
        Self {
            action: action.to_owned(),
            actor_id: actor_id.map(str::to_owned),
            at,
            detail: None,
        }
    }

    /// An entry for one recorded action: the action code comes from the
    /// detail, so the two can never disagree.
    #[must_use]
    pub fn with_detail(
        detail: ActionLogDetail,
        actor_id: Option<&str>,
        at: OffsetDateTime,
    ) -> Self {
        Self {
            action: detail.action().to_owned(),
            actor_id: actor_id.map(str::to_owned),
            at,
            detail: Some(detail),
        }
    }
}

impl<'de> Deserialize<'de> for ActionLogEntry {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Raw {
            action: String,
            #[serde(default)]
            actor_id: Option<String>,
            #[serde(with = "time::serde::rfc3339")]
            at: OffsetDateTime,
            #[serde(default)]
            detail: Option<serde_json::Value>,
        }

        let raw = Raw::deserialize(deserializer)?;
        let detail = match raw.detail {
            None => None,
            Some(value) => Some(ActionLogDetail::decode(&raw.action, value).ok_or_else(|| {
                serde::de::Error::custom(format!("detail does not match action {}", raw.action))
            })?),
        };
        Ok(Self {
            action: raw.action,
            actor_id: raw.actor_id,
            at: raw.at,
            detail,
        })
    }
}

/// Public room-security block: secrets persist server-side, never reach clients.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomSecurity {
    pub join_password_enabled: bool,
    #[serde(
        with = "time::serde::rfc3339::option",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub join_password_updated_at: Option<OffsetDateTime>,
    pub admission_version: u64,
    pub default_join_role: Role,
    /// PHC-format argon2id hash of the join password. Server-side only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub join_password_hash: Option<String>,
    /// B64 salt the PHC hash was computed with (also embedded in the PHC
    /// string; stored separately for audit convenience). Server-side only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub join_password_salt: Option<String>,
}

impl Default for RoomSecurity {
    fn default() -> Self {
        Self {
            join_password_enabled: false,
            join_password_updated_at: None,
            admission_version: 1,
            default_join_role: Role::Guest,
            join_password_hash: None,
            join_password_salt: None,
        }
    }
}

/// The persisted room record (`room:{id}:state`, no TTL).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomState {
    pub room_id: String,
    /// Persisted owner; changed only via ownership transfer, never derived from presence.
    pub owner_id: String,
    pub owner_kind: OwnerKind,
    /// When the owner last changed.
    #[serde(with = "time::serde::rfc3339")]
    pub owner_updated_at: OffsetDateTime,
    /// Who created the room (audit); stable across ownership transfers.
    pub creator: Creator,
    /// Per-room YouTube IFrame override: `Some(on/off)` pins the
    /// room, `None` falls back to the `YOUTUBE_IFRAME_DEFAULT` server
    /// setting. Absent in stored records without the field (`serde(default)`
    /// backfills `None`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub youtube_iframe: Option<bool>,
    /// The room's SponsorBlock settings; `None` means the defaults (on, with
    /// [`SponsorMode::default_for`] per category).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sponsor_block: Option<SponsorBlockSettings>,
    /// Optional room display name: shown in the header and My
    /// rooms instead of the slug. The slug stays the room id, the URL, and
    /// the telemetry key. `None` (or absent in stored records without the
    /// field) falls back to the slug. Never logged or shipped to telemetry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    /// `true` for rooms created with a custom slug: they are never swept.
    /// Random-slug rooms are temporary. Absent in stored records without the
    /// field (`serde(default)` backfills `false`); [`is_permanent`] treats
    /// custom-slug records as permanent anyway.
    #[serde(default)]
    pub permanent: bool,
    /// When the room last became empty: set when the last participant leaves
    /// (or at creation), cleared when someone joins. Absent in stored records
    /// without the field (`serde(default)` backfills `None`, which the sweeper
    /// treats as "unknown, keep").
    #[serde(
        with = "time::serde::rfc3339::option",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub empty_since: Option<OffsetDateTime>,
    pub playlist: Vec<PlaylistItem>,
    pub playback: Playback,
    pub participants: HashMap<String, Participant>,
    #[serde(deserialize_with = "crate::room::actionlog::deserialize_action_log")]
    pub action_log: Vec<ActionLogEntry>,
    pub room_security: RoomSecurity,
    /// When the room was created (never changes).
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    /// The room instance: a random uuid set once when the room is created and
    /// kept across renames. A room deleted and created again under the same
    /// slug gets a new one. Nil only for a record built in memory without the
    /// creator (see [`create_room_state`]).
    pub instance_id: uuid::Uuid,
    /// When the record last changed.
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
    pub generation: u64,
    /// CAS fencing counter: `0` for records stored before fencing (`serde(default)` backfills); bumped on
    /// every `bakawatch_realtime::room::store::room_state_update` write.
    #[serde(default)]
    pub revision: u64,
}

impl RoomState {
    /// Merge the halves into the working record. Presence rows without a
    /// stored role are guests; the durable half is the source of truth for
    /// everything it holds. An item without a resolved entry reads as pending.
    #[must_use]
    pub fn merge<S: std::hash::BuildHasher>(
        durable: DurableRoom,
        ephemeral: EphemeralRoom,
        resolved: &HashMap<String, ResolvedItem, S>,
    ) -> Self {
        let mut participants =
            HashMap::with_capacity(ephemeral.participants.len().max(durable.roles.len()));
        for (uid, role) in &durable.roles {
            let transient = ephemeral.participants.get(uid);
            participants.insert(
                uid.clone(),
                Participant {
                    role: *role,
                    username: transient.and_then(|live| live.username.clone()),
                    connected_at: transient
                        .map_or(OffsetDateTime::UNIX_EPOCH, |live| live.connected_at),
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
        let playlist = durable
            .playlist
            .into_iter()
            .map(|item| {
                let plan = resolved
                    .get(&item.id)
                    .cloned()
                    .unwrap_or_else(|| ResolvedItem::pending(item.source_kind));
                item.merge(&plan)
            })
            .collect();
        Self {
            room_id: durable.room_id,
            owner_id: durable.owner_id,
            owner_kind: durable.owner_kind,
            owner_updated_at: durable.owner_updated_at,
            creator: durable.creator,
            youtube_iframe: durable.youtube_iframe,
            sponsor_block: durable.sponsor_block,
            display_name: durable.display_name,
            permanent: durable.permanent,
            empty_since: durable.empty_since,
            playlist,
            playback: ephemeral.playback,
            participants,
            action_log: ephemeral.action_log,
            room_security: durable.room_security,
            updated_at: durable.updated_at.max(ephemeral.updated_at),
            generation: ephemeral.generation,
            revision: ephemeral.revision,
            created_at: durable.created_at,
            instance_id: durable.instance_id,
        }
    }
}

impl RoomState {
    /// Persisted action-log entries, newest first (reverse of append order).
    #[must_use]
    pub fn persisted_action_log(&self) -> Vec<&ActionLogEntry> {
        self.action_log.iter().rev().collect()
    }
}

/// Effective YouTube IFrame playback for a room: the per-room
/// override wins when set, otherwise the `YOUTUBE_IFRAME_DEFAULT` server
/// setting applies.
#[must_use]
pub fn youtube_iframe_effective(state: &RoomState, default: bool) -> bool {
    state.youtube_iframe.unwrap_or(default)
}

/// Build a fresh room state: the creator is also the first owner. `now_ms` is
/// the clock reading: the playback clock takes it as millis, the stamped
/// instants take it as [`from_unix_millis`].
#[must_use]
pub fn create_room_state(
    room_id: &str,
    owner_id: &str,
    owner_kind: OwnerKind,
    now_ms: i64,
) -> RoomState {
    let now = from_unix_millis(now_ms);
    RoomState {
        room_id: room_id.to_owned(),
        owner_id: owner_id.to_owned(),
        owner_kind,
        owner_updated_at: now,
        creator: Creator {
            id: owner_id.to_owned(),
            kind: owner_kind,
        },
        youtube_iframe: None,
        sponsor_block: None,
        display_name: None,
        permanent: false,
        // Created with no participants: empty from the start.
        // The creator's join clears this through `add_participant`.
        empty_since: Some(now),
        playlist: Vec::new(),
        playback: Playback {
            server_now_ms: now_ms,
            ..Playback::default()
        },
        participants: HashMap::new(),
        action_log: Vec::new(),
        room_security: RoomSecurity::default(),
        created_at: now,
        instance_id: uuid::Uuid::nil(),
        updated_at: now,
        generation: 1,
        revision: 0,
    }
}
