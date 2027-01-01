//! What a Doctor report holds.

use super::*;

/// A bounded, read-only Project Doctor observation. `evidence` contains only
/// safe facts (names, counts, statuses, and versions); it must never contain
/// environment values or command output copied from an untrusted process.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DoctorCheck {
    pub id: String,
    pub label: String,
    /// `pass`, `warn`, `fail`, `unknown`, or `skip` (does not apply).
    pub state: String,
    pub summary: String,
    pub evidence: Vec<String>,
    pub fix_preview: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProjectDoctorReport {
    pub project_root: String,
    pub project_name: String,
    pub stacks: Vec<String>,
    pub component_count: usize,
    pub required_env_names: Vec<String>,
    pub overall_state: String,
    pub checks: Vec<DoctorCheck>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ProbeMode {
    /// Ask the tools, Git and the ports.
    Runtime,
    /// Only look for the tools on the PATH.
    Presence,
    /// Look at the project's files and nothing else.
    Passive,
}
