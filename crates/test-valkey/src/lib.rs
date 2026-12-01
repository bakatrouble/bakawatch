//! Test-only Valkey for the live-Valkey tests.
//!
//! [`valkey_test_url`] returns `VALKEY_TEST_URL` when it is set. Otherwise it
//! starts one `valkey/valkey` container for the test process (testcontainers,
//! needs Docker) and returns its URL. The container is stopped and removed when
//! the process exits, normally or not (`ctor` `dtor`; Ctrl-C and SIGTERM are
//! covered by testcontainers' watchdog).
//!
//! This crate exists apart from `bakawatch-store` because `ctor`'s `dtor`
//! macro needs `unsafe`, which the store's lint table forbids.

use std::sync::{Mutex, OnceLock};

use testcontainers::core::{IntoContainerPort, WaitFor};
use testcontainers::runners::SyncRunner;
use testcontainers::{Container, GenericImage};

/// Image for the test container. Pinned to a major line so runs are repeatable.
const VALKEY_IMAGE: &str = "valkey/valkey";
const VALKEY_TAG: &str = "9";
/// Log line Valkey prints once it accepts connections (stdout).
const VALKEY_READY: &str = "Ready to accept connections";

/// The process's container. Taken out by [`stop_valkey_container`] at exit,
/// since a static is otherwise never dropped.
static VALKEY_CONTAINER: Mutex<Option<Container<GenericImage>>> = Mutex::new(None);
/// URL of the container, set once it is running.
static VALKEY_URL: OnceLock<String> = OnceLock::new();

/// Valkey URL for tests: `VALKEY_TEST_URL` when set, otherwise the process's
/// container, started on first use.
///
/// # Panics
///
/// Panics when no URL is set and Docker cannot start the container.
#[must_use]
pub fn valkey_test_url() -> String {
    if let Ok(url) = std::env::var("VALKEY_TEST_URL") {
        return url;
    }
    VALKEY_URL
        .get_or_init(|| {
            // A plain thread: the blocking runner must not run inside a Tokio
            // runtime, and the tests call this from async code.
            let (container, url) = std::thread::spawn(start_valkey_container)
                .join()
                .expect("valkey test container thread");
            *VALKEY_CONTAINER.lock().expect("valkey container lock") = Some(container);
            url
        })
        .clone()
}

/// Removes the process's container when the test process exits.
#[ctor::dtor]
fn stop_valkey_container() {
    if let Ok(mut slot) = VALKEY_CONTAINER.lock()
        && let Some(container) = slot.take()
    {
        let _ = container.rm();
    }
}

fn start_valkey_container() -> (Container<GenericImage>, String) {
    let container = GenericImage::new(VALKEY_IMAGE, VALKEY_TAG)
        .with_exposed_port(6379.tcp())
        .with_wait_for(WaitFor::message_on_stdout(VALKEY_READY))
        .start()
        .expect("start Valkey test container (is Docker running?)");
    let host = container.get_host().expect("test container host");
    let port = container
        .get_host_port_ipv4(6379)
        .expect("test container mapped port");
    (container, format!("redis://{host}:{port}"))
}
