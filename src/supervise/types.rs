//! What a service is, and what a run of one looks like.

use super::*;

/// A program and its arguments. Never a command line for a shell.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CommandSpec {
    pub executable: String,
    pub args: Vec<String>,
}

/// A single explicitly reviewed local process in a supervised profile.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ServiceSpec {
    pub id: String,
    pub executable: String,
    pub args: Vec<String>,
    pub cwd: String,
    #[serde(default)]
    pub env_refs: Vec<String>,
    #[serde(default)]
    pub depends_on: Vec<String>,
    #[serde(default)]
    pub readiness: Option<ReadinessCheck>,
    #[serde(default)]
    pub port: Option<u16>,
    /// Run when the service is stopped, for tools that manage processes Kazorbit
    /// did not start itself, such as containers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop: Option<CommandSpec>,
    /// The start command finishes and leaves the service up, as `ddev start`
    /// does. It stays running until its stop command is run.
    #[serde(default)]
    pub background: bool,
    /// The address to open, when it is not `http://localhost:<port>`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ReadinessCheck {
    pub host: String,
    pub port: u16,
    #[serde(default = "default_readiness_timeout_ms")]
    pub timeout_ms: u64,
}

pub(super) fn default_readiness_timeout_ms() -> u64 {
    DEFAULT_READINESS_TIMEOUT_MS
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProcessIdentity {
    pub pid: u32,
    pub executable: String,
    pub start_token: String,
}

/// The service view exposed to read-only integrations.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ManagedServiceStatus {
    pub id: String,
    pub state: String,
    pub health: String,
    pub pid: Option<u32>,
    pub message: Option<String>,
    pub logs: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SupervisionStatus {
    pub state: String,
    pub profile_id: Option<String>,
    pub services: Vec<ManagedServiceStatus>,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum RunKind {
    Profile,
    Script,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum RunState {
    Starting,
    Running,
    Exited,
    Failed,
    Stopped,
}

impl RunState {
    pub fn is_active(self) -> bool {
        matches!(self, Self::Starting | Self::Running)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Starting => "starting",
            Self::Running => "running",
            Self::Exited => "exited",
            Self::Failed => "failed",
            Self::Stopped => "stopped",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ServiceHealth {
    Starting,
    Ready,
    Unchecked,
    Completed,
    Failed,
    Stopping,
    /// The stop command did not succeed, so it may still be up.
    #[serde(rename = "stop-failed")]
    StopFailed,
    Stopped,
}

impl ServiceHealth {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Starting => "starting",
            Self::Ready => "ready",
            Self::Unchecked => "unchecked",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Stopping => "stopping",
            Self::StopFailed => "stop-failed",
            Self::Stopped => "stopped",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ServiceState {
    pub id: String,
    pub state: RunState,
    pub health: ServiceHealth,
    pub pid: Option<u32>,
    pub port: Option<u16>,
    pub message: Option<String>,
    pub logs: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Run {
    pub project_id: String,
    pub kind: RunKind,
    pub name: String,
    pub profile_id: Option<String>,
    pub state: RunState,
    pub services: Vec<ServiceState>,
    pub message: Option<String>,
}

/// Everything needed to start a profile or a script. Built from the catalog.
#[derive(Debug, Clone)]
pub struct RunRequest {
    pub project_id: String,
    pub kind: RunKind,
    pub name: String,
    pub profile_id: Option<String>,
    pub project_root: String,
    pub services: Vec<ServiceSpec>,
}

/// A run as persisted for restart recovery and read-only integrations.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RunSnapshot {
    pub run: Run,
    pub project_root: String,
    pub specs: Vec<ServiceSpec>,
    pub identities: Vec<(String, ProcessIdentity)>,
    /// The Kazorbit process supervising the run.
    pub owner: Option<ProcessIdentity>,
}
