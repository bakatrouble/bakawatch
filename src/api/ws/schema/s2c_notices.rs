//! S2C notices: deletion, rejection, admission, capabilities, clock, errors.
//!
//! Thin re-export of [`bakasync_domain::notices`] (SYNC-204 step 3). Small
//! notices that answer one socket (or fan out without a projection).

pub use bakasync_domain::notices::{
    AdmissionChangedMessage, AdmissionChangedPayload, RoomDeletedMessage, RoomDeletedPayload,
    RoomErrorMessage, RoomErrorPayload, RoomJoinRejectedMessage, RoomJoinRejectedPayload,
    SessionCapabilitiesMessage, SessionCapabilitiesPayload, SessionClockMessage,
    SessionClockPayload,
};
