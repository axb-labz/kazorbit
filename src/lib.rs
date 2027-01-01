//! Kazorbit core: the local project catalog and the operations built on it.
//!
//! Nothing in here may execute a command supplied by a scanned repository
//! unless the user explicitly asks to run it (see `supervise`).

use sha2::{Digest, Sha256};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

mod agents;
#[cfg_attr(windows, path = "windows/archive.rs")]
mod archive;
mod attention;
mod catalog;
#[cfg_attr(windows, path = "windows/cleanup.rs")]
mod cleanup;
mod desktop;
mod detect;
mod doctor;
mod env;
mod export;
mod git;
mod machine;
pub mod mcp;
mod platform;
mod redact;
mod release;
mod report;
mod runtimes;
mod scripts;
mod security;
mod setup;
mod setup_file;
mod supervise;
mod tasks;
mod workshop;

pub use agents::{agent_calls, clear_agent_calls, record_agent_call, AgentAccess, AgentCall};
pub use archive::{
    create_archive, create_archive_with_cancel, discard_interrupted_archive,
    discover_interrupted_archives, restore_archive, restore_archive_with_cancel, verify_archive,
    verify_archive_with_cancel, ArchiveCancellation, ArchiveManifest, ArchiveOperationRegistry,
    ArchiveProgress, ArchiveReceipt,
};
pub use attention::Attention;
pub use catalog::{
    Catalog, Collection, Component, GitStatus, ProfileEntry, Project, ProjectDetail, ScanReport,
    ServiceProfile, ServiceProfileSummary, SortOrder,
};
pub use cleanup::{
    execute_cleanup_plan, list_quarantine, preview_cleanup, preview_cleanup_passive,
    purge_quarantine, restore_quarantined, CleanupItem, CleanupItemReceipt, CleanupPlan,
    CleanupReceipt, QuarantineEntry,
};
pub use desktop::{
    open_external_action, open_url, save_text_file, settings_info, Settings, SettingsInfo,
};
pub use doctor::{
    inspect_project_doctor, inspect_project_doctor_passive, inspect_project_doctor_passive_without,
    DoctorCheck, ProjectDoctorReport,
};
pub use env::use_own_environment;
pub use export::{export_plan, export_project, ExportPlan, ExportReceipt};
pub use git::{sync_state, LastCommit, SyncState};
pub use machine::{listening_ports, stop_port, system_report, ListeningPort, System, Tool};
pub use platform::boot_time;
pub use redact::{redact_line, redact_lines, redact_value};
pub use release::{
    inspect_release_readiness, preview_release_diff, ReleaseFinding, ReleaseReadinessReport,
    ReleaseTemplate,
};
pub use runtimes::{runtime_checks, RuntimeCheck};
pub use scripts::Script;
pub use security::{security_scan, SecurityFinding, SecurityKind, SecurityScan};
pub use setup::Setup;

/// `fs::canonicalize` as the rest of Kazorbit does it, so paths compare equal.
pub fn canonicalize(path: impl AsRef<Path>) -> std::io::Result<PathBuf> {
    platform::canonicalize(path)
}
pub use supervise::{
    capture_process_identity, validate_service_dependencies, verify_process_identity, CommandSpec,
    ManagedServiceStatus, ProcessIdentity, ReadinessCheck, Run, RunKind, RunRequest, RunSnapshot,
    RunState, ServiceDiagnostic, ServiceHealth, ServiceManager, ServiceSpec, ServiceState,
    SupervisionStatus,
};

pub use tasks::{
    generators, plan_task, Generator, Package, Step, Task, TaskKind, TaskManager, TaskState,
};
pub use workshop::{
    add_release_file, create_from_template, delete_template, env_fix, env_report, list_templates,
    save_template, EnvFix, EnvFolder, OwnTemplate,
};

const MAX_MANIFEST_BYTES: usize = 256 * 1024;
const DEFAULT_EXCLUSIONS: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    "dist",
    "build",
    ".venv",
    "venv",
    "vendor",
    "coverage",
];

#[derive(Debug)]
pub enum CatalogError {
    Io(std::io::Error),
    Sql(sqlite::Error),
    InvalidPath(String),
    InvalidInput(String),
}

impl std::fmt::Display for CatalogError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => write!(f, "filesystem error: {error}"),
            Self::Sql(error) => write!(f, "catalog database error: {error}"),
            Self::InvalidPath(message) | Self::InvalidInput(message) => write!(f, "{message}"),
        }
    }
}

impl std::error::Error for CatalogError {}
impl From<std::io::Error> for CatalogError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}
impl From<sqlite::Error> for CatalogError {
    fn from(error: sqlite::Error) -> Self {
        Self::Sql(error)
    }
}

fn invalid(message: impl Into<String>) -> CatalogError {
    CatalogError::InvalidInput(message.into())
}

fn invalid_path(message: impl Into<String>) -> CatalogError {
    CatalogError::InvalidPath(message.into())
}

fn to_json<T: serde::Serialize + ?Sized>(value: &T) -> Result<String, CatalogError> {
    serde_json::to_string(value).map_err(|error| invalid(error.to_string()))
}

/// Files that list a project's variables without their values.
const ENV_TEMPLATES: [&str; 3] = [".env.example", ".env.sample", ".env.template"];
/// In the order Docker Compose itself prefers them.
const COMPOSE_FILES: [&str; 4] = [
    "compose.yaml",
    "compose.yml",
    "docker-compose.yaml",
    "docker-compose.yml",
];

/// Whether one folder holds the other, or they are the same.
fn overlaps(a: &Path, b: &Path) -> bool {
    a.starts_with(b) || b.starts_with(a)
}

fn plural(count: u64, word: &str) -> String {
    format!("{count} {word}{}", if count == 1 { "" } else { "s" })
}

/// Expand a leading `~` typed by the user into their home directory. Only space
/// before the path is dropped: a folder name may end with one, and trimming it
/// would name its neighbour.
pub fn expand_tilde(path: &str) -> PathBuf {
    match (path.trim_start(), platform::home_dir()) {
        ("~", Some(home)) => home,
        (value, Some(home))
            if value.starts_with("~/") || (cfg!(windows) && value.starts_with("~\\")) =>
        {
            home.join(&value[2..])
        }
        (value, _) => PathBuf::from(value),
    }
}

fn canonical_directory(path: &Path) -> Result<PathBuf, CatalogError> {
    let canonical = platform::canonicalize(path).map_err(|error| {
        invalid_path(format!(
            "cannot access folder '{}': {error}",
            path.display()
        ))
    })?;
    if !canonical.is_dir() {
        return Err(invalid_path(format!(
            "'{}' is not a folder",
            path.display()
        )));
    }
    Ok(canonical)
}

/// `true` only for a real file; symlinks are never followed out of a project.
fn is_regular_file(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|metadata| metadata.file_type().is_file())
        .unwrap_or(false)
}

/// Bounded UTF-8 read of a regular, non-symlink file.
fn safe_manifest_text(path: &Path) -> Option<String> {
    if !is_regular_file(path) {
        return None;
    }
    let mut bytes = Vec::new();
    fs::File::open(path)
        .ok()?
        .take(MAX_MANIFEST_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > MAX_MANIFEST_BYTES {
        return None;
    }
    String::from_utf8(bytes).ok()
}

fn read_json(path: &Path) -> Option<serde_json::Value> {
    serde_json::from_str(&safe_manifest_text(path)?).ok()
}

fn folder_name(path: &Path) -> String {
    path.file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .unwrap_or("Untitled project")
        .to_string()
}

fn stable_id(value: &str) -> String {
    let digest = Sha256::digest(value.as_bytes());
    format!("proj_{}", hex_bytes(&digest[..16]))
}

/// A new identifier that does not collide when a name is reused after a rename.
fn unique_id(seed: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();
    stable_id(&format!("{seed}:{nanos}"))
}

fn hex_bytes(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        output.push(HEX[(byte >> 4) as usize] as char);
        output.push(HEX[(byte & 0x0f) as usize] as char);
    }
    output
}

fn now_seconds() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or_default()
}
