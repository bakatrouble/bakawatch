//! Instants: the clock helper and the RFC 3339 wire form of every instant the
//! room record, the action log, and the admin listings carry.

use bakawatch_schema::http::AdminIdentityLink;
use bakawatch_schema::instant::from_unix_millis;
use bakawatch_schema::room::{ActionLogEntry, Participant, Role};
use bakawatch_schema::shared::room::security::RoomSecurityPublic;
use time::OffsetDateTime;

/// 2023-11-14T22:13:20.123Z
const MILLIS: i64 = 1_700_000_000_123;
const MILLIS_RFC3339: &str = "2023-11-14T22:13:20.123Z";

#[test]
fn a_clock_reading_is_the_same_instant_to_the_millisecond() {
    let at = from_unix_millis(MILLIS);
    assert_eq!(at.unix_timestamp_nanos(), i128::from(MILLIS) * 1_000_000);
    assert_eq!(from_unix_millis(0), OffsetDateTime::UNIX_EPOCH);
    assert_eq!(
        from_unix_millis(-1_000),
        OffsetDateTime::UNIX_EPOCH - time::Duration::seconds(1)
    );
}

#[test]
fn an_out_of_range_clock_reading_clamps_to_the_date_bounds() {
    assert_eq!(from_unix_millis(i64::MAX).year(), 9999);
    assert_eq!(from_unix_millis(i64::MIN).year(), -9999);
}

/// A room's action log as the reader sees it: one entry per array element.
#[derive(serde::Deserialize)]
struct Log {
    #[serde(deserialize_with = "bakawatch_schema::room::actionlog::deserialize_action_log")]
    entries: Vec<ActionLogEntry>,
}

fn read_log(entry: &serde_json::Value) -> Vec<ActionLogEntry> {
    serde_json::from_value::<Log>(serde_json::json!({ "entries": [entry] }))
        .expect("the log is an object")
        .entries
}

#[test]
fn an_action_log_entry_carries_its_instant_as_rfc3339() {
    let entry = ActionLogEntry::new("room.created", Some("u1"), from_unix_millis(MILLIS));
    let json = serde_json::to_value(&entry).expect("serializes");
    assert_eq!(json["at"], MILLIS_RFC3339);
    assert_eq!(read_log(&json), vec![entry]);
}

#[test]
fn integer_instant_entry_is_dropped() {
    let raw = serde_json::json!({ "action": "room.created", "at": MILLIS });
    assert!(read_log(&raw).is_empty());
}

#[test]
fn a_participant_join_time_round_trips_as_rfc3339() {
    let participant = Participant::new(Role::Guest, from_unix_millis(MILLIS));
    let json = serde_json::to_value(&participant).expect("serializes");
    assert_eq!(json["connectedAt"], MILLIS_RFC3339);
    let back: Participant = serde_json::from_value(json).expect("parses");
    assert_eq!(back, participant);
}

#[test]
fn the_password_stamp_is_absent_until_set_and_rfc3339_after() {
    let unset = RoomSecurityPublic {
        join_password_enabled: false,
        join_password_updated_at: None,
        admission_version: 1,
        default_join_role: Role::Guest,
    };
    let json = serde_json::to_value(&unset).expect("serializes");
    assert!(json.get("joinPasswordUpdatedAt").is_none());

    let set = RoomSecurityPublic {
        join_password_updated_at: Some(from_unix_millis(MILLIS)),
        ..unset
    };
    let json = serde_json::to_value(&set).expect("serializes");
    assert_eq!(json["joinPasswordUpdatedAt"], MILLIS_RFC3339);
    let back: RoomSecurityPublic = serde_json::from_value(json).expect("parses");
    assert_eq!(back, set);
}

#[test]
fn an_identity_link_time_is_rfc3339() {
    let link = AdminIdentityLink {
        provider: "oidc".to_owned(),
        linked_at: from_unix_millis(MILLIS),
    };
    let json = serde_json::to_value(&link).expect("serializes");
    assert_eq!(json["linkedAt"], MILLIS_RFC3339);
}
