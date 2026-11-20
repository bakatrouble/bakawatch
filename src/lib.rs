//! bakasync library root.
//!
//! Modules are declared here so integration tests can exercise the real
//! router; the binary (`main.rs`) builds on top of this crate.

pub mod auth;
pub mod cli;
pub mod config;
pub mod error;
pub mod http_problem;
pub mod media;
pub mod openapi;
pub mod problem_schema;
pub mod ratelimit;
pub mod realtime;
pub mod routes;
pub mod storage;
pub mod telemetry;
pub mod web;
pub mod ws;
pub mod ws_schema;

#[cfg(test)]
extern crate self as bakasync;
