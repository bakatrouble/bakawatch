//! Standalone script tests and the shared in-process support module.

//! Shared test support: the spawned-kevy server plus the in-process
//! [`kevy_store::KevyStore`] backend. Dead code is allowed here because
//! each test binary includes this module but uses only part of it.
#![allow(dead_code)]

pub mod kevy_server;
pub mod kevy_store;

#[allow(unused_imports)]
pub use kevy_server::KevyServer;
