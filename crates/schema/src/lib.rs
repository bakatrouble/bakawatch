//! Shared schema: every message and DTO shape the server and clients share.
//!
//! * [`ws`]: the WebSocket protocol: client envelopes and commands, and the
//!   server envelope.
//! * [`shared`]: payloads both the WebSocket and HTTP layers use (snapshots,
//!   notices, playlist and playback messages, the playback mode, and the
//!   in-process fan-out channel).
//! * [`room`]: the room record and its value types (roles, playlist, playback,
//!   participants, presence, the action log, the join-password record).
//! * [`http`]: the HTTP request and response DTOs.
//! * [`account`]: the account view the store hands to the crates above it.
//! * [`audit`]: the admin audit actions.
//!
//! Pure serde types with no transport.

pub mod account;
pub mod audit;
pub mod http;
pub mod instant;
pub mod lenient;
pub mod room;
pub mod shared;
pub mod tri_state;
pub mod ws;

pub(crate) mod variant_name;
