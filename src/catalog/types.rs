//! The records the catalog hands out.

use super::*;

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct Project {
    pub id: String,
    pub root: String,
    pub name: String,
    pub stacks: Vec<String>,
    pub evidence: Vec<String>,
    pub lifecycle: String,
    pub last_opened: Option<i64>,
    pub tags: Vec<String>,
    pub git: GitStatus,
    /// The folder no longer exists where it was.
    #[serde(default)]
    pub missing: bool,
    /// Serialized as `git.last_commit`.
    #[serde(default, skip)]
    pub last_commit: Option<LastCommit>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GitStatus {
    pub state: String,
    pub branch: Option<String>,
    pub dirty: Option<bool>,
}

impl Serialize for Project {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Git<'a> {
            state: &'a str,
            branch: &'a Option<String>,
            dirty: Option<bool>,
            last_commit: Option<&'a LastCommit>,
        }
        let mut project = serializer.serialize_struct("Project", 10)?;
        project.serialize_field("id", &self.id)?;
        project.serialize_field("root", &self.root)?;
        project.serialize_field("name", &self.name)?;
        project.serialize_field("stacks", &self.stacks)?;
        project.serialize_field("evidence", &self.evidence)?;
        project.serialize_field("lifecycle", &self.lifecycle)?;
        project.serialize_field("last_opened", &self.last_opened)?;
        project.serialize_field("tags", &self.tags)?;
        project.serialize_field("missing", &self.missing)?;
        project.serialize_field(
            "git",
            &Git {
                state: &self.git.state,
                branch: &self.git.branch,
                dirty: self.git.dirty,
                // A passive view must not leak cached repository content.
                last_commit: self
                    .last_commit
                    .as_ref()
                    .filter(|_| self.git.state != "not-checked"),
            },
        )?;
        project.end()
    }
}

/// One launchable command of a saved profile.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProfileEntry {
    pub id: String,
    pub project_id: String,
    pub name: String,
    pub executable: String,
    pub args: Vec<String>,
    pub cwd: String,
    pub env_refs: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ServiceProfile {
    pub id: String,
    pub project_id: String,
    pub name: String,
    /// Canonical project root captured from the owning catalog record. Launch
    /// revalidates this directory and every service cwd at the spawn boundary.
    pub project_root: String,
    pub services: Vec<ServiceSpec>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ServiceProfileSummary {
    pub id: String,
    pub project_id: String,
    pub name: String,
    pub services: Vec<ServiceSpec>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProjectDetail {
    pub project: Project,
    pub profiles: Vec<ProfileEntry>,
    pub components: Vec<Component>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Component {
    pub id: String,
    pub project_id: String,
    pub name: String,
    pub root: String,
    pub stacks: Vec<String>,
    pub evidence: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Collection {
    pub id: String,
    pub name: String,
    pub project_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ScanReport {
    pub projects: Vec<Project>,
    pub skipped: Vec<String>,
    /// Projects left out because they were removed from the library before.
    pub removed: usize,
    pub canceled: bool,
}

/// How far an import has got, so a test can cancel it part way.
#[cfg_attr(not(test), allow(dead_code))]
pub(super) struct ScanProgress {
    pub(super) candidates: usize,
    pub(super) imported: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortOrder {
    Name,
    Recent,
}
