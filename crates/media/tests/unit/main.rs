#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test code: a panic is the failure report"
)]

mod config;
mod duration;
mod ffprobe;
mod local;
mod model;
mod proxy;
mod resolve;
mod sponsorblock;
mod thumbnail;
mod upstream;
mod ytdlp;

mod support;
