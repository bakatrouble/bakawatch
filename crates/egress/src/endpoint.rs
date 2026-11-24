//! The one egress address of this process.
//!
//! The binary starts the proxy once, before any media client or the yt-dlp
//! handle is built, and records the bound address here. The media layer's
//! reqwest builders read it to install an explicit proxy, so ambient
//! `HTTP_PROXY`/`NO_PROXY` variables cannot change the path.
//!
//! Tests never call [`install`]: without it the builders stay direct, which
//! keeps unit and integration tests on their local listeners.

use std::net::SocketAddr;
use std::sync::OnceLock;

static ENDPOINT: OnceLock<SocketAddr> = OnceLock::new();

/// Record this process's egress address.
///
/// Returns `false` when a different address was recorded earlier: clients
/// already built against the first proxy cannot be retargeted, so a second
/// bind is a startup bug rather than a silent switch.
#[must_use]
pub fn install(addr: SocketAddr) -> bool {
    match ENDPOINT.set(addr) {
        Ok(()) => true,
        Err(existing) => existing == addr,
    }
}

/// The recorded egress address, once the binary installed it.
#[must_use]
pub fn address() -> Option<SocketAddr> {
    ENDPOINT.get().copied()
}

/// The reqwest proxy URL (`http://127.0.0.1:PORT`) for the recorded egress
/// address, or `None` when the proxy is not running in this process.
#[must_use]
pub fn proxy_url() -> Option<String> {
    address().map(|addr| format!("http://{addr}"))
}

#[cfg(test)]
mod tests {
    use super::proxy_url;

    #[test]
    fn no_endpoint_before_install() {
        // This test binary never installs, so media-like callers build
        // direct clients.
        assert!(proxy_url().is_none());
    }
}
