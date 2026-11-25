//! S2C notices: deletion, rejection, admission, capabilities, clock, errors.
//!
//! Pure serde notices with no transport dependency. One child module per
//! notice family: [`lifecycle`], [`admission`], [`session`], and [`error`].

pub mod admission;
pub mod error;
pub mod lifecycle;
pub mod session;
