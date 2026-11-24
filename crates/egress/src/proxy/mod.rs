//! The in-process HTTP CONNECT egress proxy.
//!
//! CONNECT only, bound to a configured loopback address. For each connection
//! hyper parses the request head ([`server`]), the guard checks the target
//! and returns the checked addresses ([`crate::target`]), and the proxy
//! either dials one of them (pinned: the name is never resolved again) or
//! forwards the CONNECT to the configured upstream ([`upstream`]) before
//! relaying bytes. Plain-HTTP absolute-form requests are refused: media
//! fetches are https, and a proxy that also forwards absolute-form would
//! need its own request-head rewrite.
//!
//! [`no_proxy`] holds the `MEDIA__NO_PROXY` matching used to bypass the
//! upstream.

pub mod no_proxy;
pub mod server;
pub mod upstream;

#[cfg(test)]
mod tests;

use std::io;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use tokio::net::TcpListener;
use tokio::task::JoinHandle;

use crate::config::EgressConfig;
use crate::dns::SystemDns;
use crate::guard::DnsLookup;

/// Budget for one direct TCP connect attempt, per checked address.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// A running egress proxy. Dropping the handle aborts the accept loop, so a
/// test (or a shutting-down process) does not leave the listener behind.
pub struct Proxy {
    addr: SocketAddr,
    task: JoinHandle<()>,
}

impl Proxy {
    /// Bind the configured loopback address and start serving on the current
    /// Tokio runtime.
    ///
    /// # Errors
    ///
    /// The bind error (`EADDRINUSE`, a permission problem, or a race on a
    /// fixed port).
    pub async fn start(config: EgressConfig) -> io::Result<Self> {
        Self::start_with_dns(config, Arc::new(SystemDns)).await
    }

    /// [`Proxy::start`] with an injected resolver; tests use a fake DNS.
    ///
    /// # Errors
    ///
    /// The bind error, as in [`Proxy::start`].
    pub async fn start_with_dns(
        config: EgressConfig,
        dns: Arc<dyn DnsLookup + Send + Sync>,
    ) -> io::Result<Self> {
        let listener = TcpListener::bind(config.listen).await?;
        let addr = listener.local_addr()?;
        let policy = Arc::new(server::Policy { config, dns });
        let task = tokio::spawn(server::accept_loop(listener, policy));
        tracing::info!(%addr, "egress proxy listening");
        Ok(Self { addr, task })
    }

    /// The bound address (the configured port `0` resolves to a real one).
    #[must_use]
    pub fn local_addr(&self) -> SocketAddr {
        self.addr
    }

    /// Reqwest/yt-dlp proxy URL for the bound address.
    #[must_use]
    pub fn proxy_url(&self) -> String {
        format!("http://{}", self.addr)
    }
}

impl Drop for Proxy {
    fn drop(&mut self) {
        self.task.abort();
    }
}
