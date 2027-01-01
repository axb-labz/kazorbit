//! What across the library is worth looking at. Reads files and Git; runs
//! nothing a project supplies and changes nothing.

use crate::cleanup::reclaimable;
use crate::git::{self, Inspection};
use crate::plural;
use crate::{doctor::inspect_project_presence, Catalog, CatalogError, SortOrder};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// Below this, clearing build folders is not worth anyone's time.
const WORTH_CLEARING: u64 = 500 * 1_000_000;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Attention {
    pub project_id: String,
    /// `git`, `checks`, `dependencies`, `disk`, `ports` or `missing`.
    pub kind: &'static str,
    /// `bad`, `warn` or `note`.
    pub level: &'static str,
    pub title: String,
    pub detail: String,
    /// What can be done about it: `editor`, `push`, `terminal`, `install`,
    /// `clean`, `checks`, `folder` or `open`.
    pub action: &'static str,
}

fn item(
    project_id: &str,
    kind: &'static str,
    level: &'static str,
    title: impl Into<String>,
    detail: impl Into<String>,
    action: &'static str,
) -> Attention {
    Attention {
        project_id: project_id.to_string(),
        kind,
        level,
        title: title.into(),
        detail: detail.into(),
        action,
    }
}

fn size(bytes: u64) -> String {
    if bytes >= 1_000_000_000 {
        format!("{:.1} GB", bytes as f64 / 1e9)
    } else {
        format!("{} MB", bytes / 1_000_000)
    }
}

fn version_control(id: &str, root: &Path, found: &mut Vec<Attention>) {
    let summary = git::inspect(root);
    match summary.state {
        Inspection::NotRepository => found.push(item(
            id,
            "git",
            "note",
            "Not under version control",
            "A change or a deletion here cannot be undone.",
            "terminal",
        )),
        Inspection::Unknown => found.push(item(
            id,
            "git",
            "note",
            "Git status could not be read",
            "The repository may be damaged, or took too long to answer.",
            "terminal",
        )),
        Inspection::Known => {
            let branch = summary.branch.as_deref().unwrap_or("a detached commit");
            if summary.dirty == Some(true) {
                found.push(item(
                    id,
                    "git",
                    "warn",
                    "Changes not committed",
                    format!("On {branch}."),
                    "editor",
                ));
            }
            match git::unpushed(root) {
                Some(git::Unpushed::NoRemote) => found.push(item(
                    id,
                    "git",
                    "note",
                    "No remote repository",
                    "Its history exists only on this computer.",
                    "terminal",
                )),
                Some(git::Unpushed::Commits(count)) if count > 0 => found.push(item(
                    id,
                    "git",
                    "warn",
                    format!("{} not pushed", plural(count, "commit")),
                    format!("On {branch}. Push to keep a copy elsewhere."),
                    "push",
                )),
                Some(git::Unpushed::Unpublished(count)) if count > 0 => found.push(item(
                    id,
                    "git",
                    "warn",
                    format!("{} not pushed", plural(count, "commit")),
                    match summary.branch.as_deref() {
                        Some(name) => format!(
                            "The branch {name} is not published yet. Publish it with git push -u."
                        ),
                        None => {
                            "Made on a detached commit. Put them on a branch to push them.".into()
                        }
                    },
                    "terminal",
                )),
                _ => {}
            }
        }
    }
}

impl Catalog {
    /// What is worth knowing about one project right now.
    pub fn attention(&self, project_id: &str) -> Result<Vec<Attention>, CatalogError> {
        let project = self
            .get_project(project_id)?
            .map(|detail| detail.project)
            .ok_or_else(|| crate::invalid("project does not exist"))?;
        let id = project.id.as_str();
        let root = Path::new(&project.root);
        let mut found = Vec::new();
        if !root.is_dir() {
            found.push(item(
                id,
                "missing",
                "bad",
                "Folder is missing",
                "It was moved or deleted. Restore it, or remove it from your library.",
                "folder",
            ));
            return Ok(found);
        }
        version_control(id, root, &mut found);
        if let Ok(report) = inspect_project_presence(root) {
            for check in &report.checks {
                if check.state == "fail" {
                    found.push(item(
                        id,
                        "checks",
                        "bad",
                        &check.label,
                        &check.summary,
                        "checks",
                    ));
                }
                if check.id == "dependencies"
                    && check
                        .evidence
                        .iter()
                        .any(|line| line.contains("not installed"))
                {
                    found.push(item(
                        id,
                        "dependencies",
                        "warn",
                        "Dependencies not installed",
                        "Install them before starting the project.",
                        "install",
                    ));
                }
            }
        }
        if let Some((bytes, folders)) = reclaimable(root) {
            if bytes >= WORTH_CLEARING {
                found.push(item(
                    id,
                    "disk",
                    "note",
                    format!("{} can be cleared", size(bytes)),
                    format!("Rebuildable: {}. See Storage.", folders.join(", ")),
                    "clean",
                ));
            }
        }
        Ok(found)
    }

    /// Projects whose saved setups want the same port, so cannot run together.
    pub fn port_clashes(&self) -> Result<Vec<Attention>, CatalogError> {
        let projects = self.list_projects(None, None, SortOrder::Name)?;
        let mut users: BTreeMap<u16, BTreeSet<(String, String)>> = BTreeMap::new();
        for project in projects.iter().filter(|p| p.lifecycle != "archived") {
            for profile in self.list_service_profiles(&project.id)? {
                for port in profile.services.iter().filter_map(|service| service.port) {
                    users
                        .entry(port)
                        .or_default()
                        .insert((project.name.clone(), project.id.clone()));
                }
            }
        }
        let mut found = Vec::new();
        for (port, sharing) in users.into_iter().filter(|(_, users)| users.len() > 1) {
            for (_, id) in &sharing {
                let others: Vec<&str> = sharing
                    .iter()
                    .filter(|(_, other)| other != id)
                    .map(|(name, _)| name.as_str())
                    .collect();
                found.push(item(
                    id,
                    "ports",
                    "note",
                    format!("Port {port} is also used by {}", others.join(", ")),
                    "They cannot run at the same time.",
                    "open",
                ));
            }
        }
        Ok(found)
    }
}
