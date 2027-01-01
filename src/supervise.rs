//! Launch and supervise the services the user asked for.
//!
//! Every service runs in its own process group so that stopping it also stops
//! whatever it spawned (npm, cargo, artisan and friends are all wrappers).
//! The registry lock is never held while waiting, so status is always available.

use crate::overlaps;
use crate::{canonical_directory, env, invalid, invalid_path, platform, CatalogError};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::fs;
use std::io::Read;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

mod control;
mod diagnose;
mod identity;
mod launch;
mod logs;
mod process;
mod record;
mod session;
mod types;
mod validate;
pub(crate) use diagnose::diagnose;
pub use diagnose::ServiceDiagnostic;
use identity::*;
pub use identity::{capture_process_identity, verify_process_identity};
use logs::*;
use process::*;
use record::*;
pub use types::{
    CommandSpec, ManagedServiceStatus, ProcessIdentity, ReadinessCheck, Run, RunKind, RunRequest,
    RunSnapshot, RunState, ServiceHealth, ServiceSpec, ServiceState, SupervisionStatus,
};
#[cfg(test)]
pub(crate) use validate::resolve_executable;
pub use validate::validate_service_dependencies;
use validate::*;
pub(crate) use validate::{blocked_service_action, validate_service_spec};

const MAX_LOG_LINES: usize = 200;
const MAX_LOG_LINE_BYTES: usize = 4096;
/// Log lines kept in a persisted snapshot (and therefore visible over MCP).
const SNAPSHOT_LOG_LINES: usize = 100;
const STOP_GRACE: Duration = Duration::from_secs(5);
/// How long a tool such as `ddev` or `docker compose` may take to stop.
const STOP_COMMAND_TIMEOUT: Duration = Duration::from_secs(120);
/// How long a start command that finishes on its own may take. The first start
/// of a container project downloads images.
const BACKGROUND_START_TIMEOUT: Duration = Duration::from_secs(30 * 60);
const DEFAULT_READINESS_TIMEOUT_MS: u64 = 60_000;
const MAX_READINESS_TIMEOUT_MS: u64 = 600_000;

fn canceled_error() -> CatalogError {
    invalid("service startup canceled; started services were stopped")
}

#[derive(Default)]
pub struct ServiceManager {
    registry: Mutex<Registry>,
    /// Signalled whenever a stop finishes.
    stopped: Condvar,
    stop_background_on_exit: AtomicBool,
}

impl ServiceManager {
    /// Whether closing also stops services their own tool keeps running, such as
    /// a DDEV project. Off by default: they are left up and picked up again.
    pub fn set_stop_background_on_exit(&self, stop: bool) {
        self.stop_background_on_exit.store(stop, Ordering::SeqCst);
    }

    /// Wait for stops other callers have under way. Each is bounded, and the
    /// deadline only guards against a thread that died part way.
    fn wait_for_stops<'a>(
        &self,
        mut registry: MutexGuard<'a, Registry>,
        busy: impl Fn(&Registry) -> bool,
    ) -> MutexGuard<'a, Registry> {
        let deadline = Instant::now() + STOP_COMMAND_TIMEOUT * 5;
        while busy(&registry) && Instant::now() < deadline {
            registry = self
                .stopped
                .wait_timeout(registry, Duration::from_millis(100))
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .0;
        }
        registry
    }

    fn lock(&self) -> MutexGuard<'_, Registry> {
        // A panic elsewhere must never make running services uncontrollable.
        self.registry
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// Dropping the manager must never leave services running.
impl Drop for ServiceManager {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
mod tests;
