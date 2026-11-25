//! Real-socket tests for the CONNECT proxy: literal-IP targets, a local
//! CONNECT client, a fake upstream proxy, and an injected DNS.
//!
//! Every listener binds `127.0.0.1:0`; nothing resolves outside the fakes.

mod harness;
mod plain_http;
mod tunnel;
mod upstream;
