//! HTTP surface: the REST handlers plus the served OpenAPI document.
//!
//! The REST module name is not decided yet; it keeps its current `api/rest`
//! shape for this step (SYNC-208).

pub mod openapi;
pub mod rest;
