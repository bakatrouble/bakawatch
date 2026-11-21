//! Rate-limiting primitives (PLAN §2.7, §4).
//!
//! HTTP routes get `tower-governor` layers from [`http`]; WS handlers get
//! in-process per-`(room, user)` GCRA buckets from [`ws`]; key types and key
//! extractors live in [`keys`]; the store-backed login throttle lives in
//! [`throttle`].
//!
//! Fail-closed everywhere: a request that cannot be keyed is denied, a store
//! error surfaces as `Err` (the auth handler must deny on `Err`), and the
//! in-process WS buckets have no I/O to fail. WS buckets are per-process by
//! design (PLAN §4: single node, no Valkey pub/sub).

use std::num::NonZeroU32;

pub mod http;
pub mod keys;
pub mod metrics;
pub mod throttle;
pub mod ws;

pub use http::{
    KeyedRateLimitLayer, MEDIA_CHECK_BURST, MEDIA_CHECK_PER_MINUTE, OTLP_IP_BURST,
    OTLP_IP_PER_MINUTE, PLAYLIST_PREVIEW_BURST, PLAYLIST_PREVIEW_PER_MINUTE, PROXY_IP_BURST,
    PROXY_IP_PER_MINUTE, PROXY_TOKEN_BURST, PROXY_TOKEN_PER_MINUTE, keyed_limit, media_check_limit,
    otlp_ip_limit, playlist_preview_limit, proxy_ip_limit, proxy_token_limit,
};
pub use keys::{ClientIpExtractor, ProxyTokenExtractor, RoomUser, SessionUserExtractor};
pub use metrics::{
    MEDIA_CHECK, PLAYLIST_PREVIEW, PROXY_IP, PROXY_TOKEN, RateLimitMetrics, RejectionCounter,
    count_rejections,
};
pub use throttle::{
    LOGIN_FAIL_WINDOW_SECS, LOGIN_MAX_FAILS_PER_IP, LOGIN_MAX_FAILS_PER_USER, ThrottleDecision,
    ThrottleStore, check_login_throttle, evaluate_login_throttle, login_throttle_keys,
    record_login_failure,
};
pub use ws::{WsCheck, WsMessageKind, WsRateLimits};

/// `NonZeroU32` from a documented rate-limit literal. The match evaluates at
/// compile time in `const` initializers, so a zero literal fails the build
/// instead of panicking at runtime; every call site below goes through a
/// `const`, never a runtime value.
pub(crate) const fn nonzero(value: u32) -> NonZeroU32 {
    match NonZeroU32::new(value) {
        Some(v) => v,
        None => panic!("rate-limit constant must be nonzero"),
    }
}
