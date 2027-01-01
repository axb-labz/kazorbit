//! What a task is and what it reports.

use super::*;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum TaskKind {
    /// Install the dependencies a project declares.
    Install,
    /// Ask the registry about known vulnerabilities.
    Audit,
    /// Ask the registry what is newer.
    Outdated,
    Fetch,
    Pull,
    Push,
    /// Git's own housekeeping, and forgetting branches a remote has deleted.
    Tidy,
    /// Start a new project with an official generator.
    Create,
}

impl TaskKind {
    pub(super) fn verb(self) -> &'static str {
        match self {
            Self::Install => "Install dependencies",
            Self::Audit => "Check for vulnerabilities",
            Self::Outdated => "Check for updates",
            Self::Fetch => "Fetch",
            Self::Pull => "Pull",
            Self::Push => "Push",
            Self::Tidy => "Tidy Git",
            Self::Create => "Create project",
        }
    }
}

/// One command of a task.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Step {
    /// The folder it runs in, relative to the project; empty for the root.
    pub folder: String,
    pub command: String,
    #[serde(skip)]
    pub(crate) dir: PathBuf,
    #[serde(skip)]
    pub(crate) program: String,
    #[serde(skip)]
    pub(crate) args: Vec<String>,
}

/// One dependency worth a look.
#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct Package {
    pub folder: String,
    pub name: String,
    pub current: Option<String>,
    pub latest: Option<String>,
    pub severity: Option<String>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum TaskState {
    Running,
    Done,
    Failed,
    Stopped,
}

#[derive(Debug, Clone, Serialize)]
pub struct Task {
    pub id: u64,
    pub kind: TaskKind,
    pub project_id: Option<String>,
    pub title: String,
    pub state: TaskState,
    /// The step that is running, counted from zero, and how many there are.
    pub step: usize,
    pub steps: usize,
    pub command: String,
    pub summary: String,
    pub packages: Vec<Package>,
    /// What the check could not cover, and why.
    pub skipped: Vec<String>,
    pub lines: VecDeque<String>,
    /// Where it works; for a new project, the folder being made.
    pub root: String,
    pub started_at: i64,
    pub finished_at: Option<i64>,
}
