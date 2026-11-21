//! Ping/pong heartbeat and the per-pong `session:clock` message.
//!
//! The server pings every [`PING_INTERVAL`]. Each pong the client returns
//! produces one `session:clock` S2C message carrying `serverNowMs` and
//! `rttMs`. The client applies the NTP-style correction
//! `offset = serverNowMs + rttMs / 2 - clientNowMs`; the server only reports
//! the two values. A peer that stops ponging is dropped after
//! [`PONG_TIMEOUT`].
//!
//! Intervals live in [`HeartbeatConfig`] so tests can run them fast.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::ws::schema::s2c_notices::{SessionClockMessage, SessionClockPayload};

/// Default interval between server pings.
pub const PING_INTERVAL: Duration = Duration::from_secs(20);
/// Default time without a pong before the socket is dropped.
pub const PONG_TIMEOUT: Duration = Duration::from_secs(30);

/// Heartbeat timing. Passed by value so tests can shrink the intervals.
#[derive(Clone, Copy, Debug)]
pub struct HeartbeatConfig {
    /// Interval between server pings.
    pub ping_interval: Duration,
    /// Time without a pong before the socket is dropped.
    pub pong_timeout: Duration,
}

impl Default for HeartbeatConfig {
    fn default() -> Self {
        Self {
            ping_interval: PING_INTERVAL,
            pong_timeout: PONG_TIMEOUT,
        }
    }
}

/// Current wall-clock time in milliseconds since the Unix epoch.
pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis().min(u128::from(u64::MAX)) as u64)
        .unwrap_or(0)
}

/// Build the `session:clock` S2C envelope (PLAN §2.3) as a JSON text frame.
///
/// Follows the shared envelope shape `{type, payload}`; `requestId` is absent
/// because the clock is server-initiated.
pub fn clock_message(server_now_ms: u64, rtt_ms: u64) -> String {
    serde_json::to_value(SessionClockMessage {
        msg_type: "session:clock".to_owned(),
        payload: SessionClockPayload {
            server_now_ms,
            rtt_ms,
        },
    })
    .map(|value| value.to_string())
    .unwrap_or_else(|_| {
        serde_json::json!({
            "type": "session:clock",
            "payload": { "serverNowMs": server_now_ms, "rttMs": rtt_ms },
        })
        .to_string()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_message_has_envelope_shape() {
        let value: serde_json::Value =
            serde_json::from_str(&clock_message(1_700_000_000_000, 42)).unwrap();
        assert_eq!(value["type"], "session:clock");
        assert_eq!(value["payload"]["serverNowMs"], 1_700_000_000_000u64);
        assert_eq!(value["payload"]["rttMs"], 42u64);
    }

    #[test]
    fn now_ms_is_plausible() {
        assert!(now_ms() > 1_700_000_000_000);
    }
}
