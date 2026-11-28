//! Room state: the record every room carries, with the small value types it
//! nests (roles, owner kind, playlist items, playback, participants, the
//! action-log entry, and the join-password record). Pure data and the
//! constructors that keep it well formed; the rules that change a room live
//! in `bakawatch-realtime` (rules) and `bakawatch-store` (publish and slugs).

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use super::actionlog::ActionLogEntry;
use super::items::ResolvedItem;
use super::participant::{Creator, Participant};
use super::playback::Playback;
use super::playlist::PlaylistItem;
use super::presence::PresenceFields;
use super::security_record::RoomSecurity;
use super::split::{DurableRoom, EphemeralRoom};
use super::sponsor::SponsorBlockSettings;
use crate::instant::from_unix_millis;

#[cfg(feature = "sea-orm")]
use sea_orm::{DeriveActiveEnum, EnumIter};

/// The kind of account behind an identity: a logged-in user id, or an
/// anonymous `userId` identity. Used for the creator audit record.
/// @openapi
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "sea-orm", derive(EnumIter, DeriveActiveEnum))]
#[cfg_attr(
    feature = "sea-orm",
    sea_orm(
        rs_type = "String",
        rename_all = "camelCase",
        db_type = "String(sea_orm::sea_query::StringLen::None)"
    )
)]
#[serde(rename_all = "camelCase")]
pub enum OwnerKind {
    /// Logged-in owner (local account or OIDC-linked user id).
    #[default]
    User,
    /// Anonymous owner (browser-kept `userId + userSecret` pair).
    Anonymous,
}

/// Room role. Owners are equal: any owner may change settings, roles,
/// kick, and manage the playlist, and the room always keeps at least one.
/// Co-hosts may mutate; guests may not. Owner status is the role itself,
/// stored per user id in the room's roles, so there is no single owner field.
/// @openapi
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "sea-orm", derive(EnumIter, DeriveActiveEnum))]
#[cfg_attr(
    feature = "sea-orm",
    sea_orm(
        rs_type = "String",
        rename_all = "camelCase",
        db_type = "String(sea_orm::sea_query::StringLen::None)"
    )
)]
#[serde(rename_all = "camelCase")]
pub enum Role {
    Owner,
    /// Runs playback and the playlist; cannot change settings, roles or kick.
    /// Serialized as `cohost`. `moderator` is read too, for live records
    /// written before the rename.
    #[serde(rename = "cohost", alias = "moderator")]
    #[cfg_attr(feature = "sea-orm", sea_orm(string_value = "cohost"))]
    CoHost,
    #[default]
    Guest,
}

/// The persisted room record (`room:{id}:state`, no TTL).
///
/// Owners are the participants whose [`Role`] is [`Role::Owner`]. A
/// participant who has left keeps its durable role (owner or co-host) with
/// the offline placeholder from [`Participant::offline`]; only guests are
/// dropped on departure.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomState {
    pub room_id: String,
    /// Who created the room (audit); the creator starts as an owner.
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
            // A guest with no live presence is not in the room: guest is the
            // default role, so the stale row carries nothing worth keeping.
            if transient.is_none() && *role == Role::Guest {
                continue;
            }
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

    /// Persisted action-log entries, newest first (reverse of append order).
    #[must_use]
    pub fn persisted_action_log(&self) -> Vec<&ActionLogEntry> {
        self.action_log.iter().rev().collect()
    }

    /// Effective YouTube IFrame playback for a room: the per-room
    /// override wins when set, otherwise the `YOUTUBE_IFRAME_DEFAULT` server
    /// setting applies.
    #[must_use]
    pub fn youtube_iframe_effective(&self, default: bool) -> bool {
        self.youtube_iframe.unwrap_or(default)
    }
}

/// Build a fresh room state: the creator starts as an owner, offline until
/// its join. `now_ms` is the clock reading: the playback clock takes it as
/// millis, the stamped instants take it as [`from_unix_millis`].
#[must_use]
pub fn create_room_state(
    room_id: &str,
    creator_id: &str,
    creator_kind: OwnerKind,
    now_ms: i64,
) -> RoomState {
    let now = from_unix_millis(now_ms);
    let mut participants = HashMap::new();
    participants.insert(creator_id.to_owned(), Participant::offline(Role::Owner));
    RoomState {
        room_id: room_id.to_owned(),
        creator: Creator {
            id: creator_id.to_owned(),
            kind: creator_kind,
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
        participants,
        action_log: Vec::new(),
        room_security: RoomSecurity::default(),
        created_at: now,
        instance_id: uuid::Uuid::nil(),
        updated_at: now,
        generation: 1,
        revision: 0,
    }
}
