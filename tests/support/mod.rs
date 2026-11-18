//! In-process stand-in server for the script tests (SYNC-98).
//!
//! [`KevyServer`] spawns the `kevy` binary (a pure-Rust Redis-compatible
//! server) on a free loopback port with a single shard (`--threads 1`, so
//! multi-key Lua scripts never hit cross-shard `CROSSSLOT` errors) and
//! kills it by PID on drop. Production stays on Valkey; this is a
//! dev-only stand-in so the store's Lua-script tests run without Docker.
//!
//! The binary is found via `KEVY_BIN`, defaulting to `kevy` on `PATH`.
//! When it is absent (or fails to start) [`KevyServer::try_start`]
//! returns `None` after printing a SKIP line, so the kevy tests pass
//! without it instead of failing CI machines that do not install kevy.

use std::io::Read as _;
use std::io::Write as _;
use std::net::TcpStream;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

/// A running kevy instance. Killed by PID (never `pkill`) on drop.
pub struct KevyServer {
    child: Child,
    port: u16,
    dir: std::path::PathBuf,
}

impl KevyServer {
    /// Spawn kevy on a free port, or `None` (with a SKIP notice) when the
    /// binary is missing or does not answer `PING` in time.
    pub fn try_start() -> Option<Self> {
        let bin = std::env::var("KEVY_BIN").unwrap_or_else(|_| "kevy".to_owned());
        let port = free_port()?;
        let dir = std::env::temp_dir().join(format!("kevy-test-{}-{port}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let mut child = match Command::new(&bin)
            .arg("--port")
            .arg(port.to_string())
            .arg("--no-aof")
            .arg("--threads")
            .arg("1")
            .arg("--dir")
            .arg(&dir)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
        {
            Ok(child) => child,
            Err(err) => {
                eprintln!("SKIP kevy test: cannot spawn {bin:?}: {err} (set KEVY_BIN)");
                return None;
            }
        };
        if !wait_for_ping(port, Duration::from_secs(10)) {
            eprintln!("SKIP kevy test: {bin:?} on port {port} never answered PING");
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        Some(Self { child, port, dir })
    }

    /// `redis://` URL of this instance.
    pub fn url(&self) -> String {
        format!("redis://127.0.0.1:{}/", self.port)
    }
}

impl Drop for KevyServer {
    fn drop(&mut self) {
        // Kill by PID via the owned handle; never signal by name.
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A currently-free loopback port (bind `:0`, keep the number, drop the
/// listener; a test-only race the readiness probe absorbs by retrying).
fn free_port() -> Option<u16> {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").ok()?;
    Some(listener.local_addr().ok()?.port())
}

/// `true` once the server answers `PING` with `PONG`.
fn wait_for_ping(port: u16, timeout: Duration) -> bool {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if let Ok(mut stream) = TcpStream::connect(("127.0.0.1", port)) {
            let _ = stream.set_read_timeout(Some(Duration::from_millis(300)));
            let _ = stream.set_write_timeout(Some(Duration::from_millis(300)));
            let mut buf = [0u8; 16];
            if stream.write_all(b"PING\n").is_ok()
                && let Ok(n) = stream.read(&mut buf)
                && (buf[..n].starts_with(b"+PONG") || buf[..n].starts_with(b"PONG"))
            {
                return true;
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}
