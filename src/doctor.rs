//! Project Doctor: read-only, deterministic checks of a project's requirements.

use crate::detect::{self, parse_cargo_manifest};
use crate::git::{self, Inspection};
use crate::platform;
use crate::{
    canonical_directory, env, folder_name, is_regular_file, safe_manifest_text, CatalogError,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

mod checks;
mod manifests;
mod parse;
mod probe;
mod types;
use checks::*;
use manifests::*;
pub(crate) use parse::valid_env_name;
use parse::*;
use probe::*;
use types::*;
pub use types::{DoctorCheck, ProjectDoctorReport};

const DOCTOR_COMMAND_TIMEOUT: Duration = Duration::from_secs(5);
const SUPPORTED_JS_PACKAGE_MANAGERS: [&str; 4] = ["npm", "pnpm", "yarn", "bun"];

/// The version a tool on the PATH reports, asked from outside any project.
/// `None` when it is not installed.
pub(crate) fn installed_version(tool: &str) -> Option<Option<String>> {
    match tool_probe(tool) {
        ToolProbe::Missing => None,
        ToolProbe::Available(version) => {
            Some(version.map(|v| v.trim_start_matches("version ").to_string()))
        }
        ToolProbe::Failed | ToolProbe::TimedOut => Some(None),
    }
}

/// The passive snapshot, with nothing under `hidden` counted as part of it.
pub fn inspect_project_doctor_passive_without(
    path: &Path,
    hidden: &[PathBuf],
) -> Result<ProjectDoctorReport, CatalogError> {
    let mut report = inspect_project_doctor_passive(path)?;
    report.component_count = detect::nested_projects(&canonical_directory(path)?)
        .into_iter()
        .filter(|nested| !hidden.iter().any(|folder| nested.starts_with(folder)))
        .count();
    Ok(report)
}

/// Inspect a project without writing to the project, catalog, or environment.
/// Only allowlisted manifest/template files are read; `.env` files containing
/// values are deliberately excluded. Desktop callers retain the runtime
/// probes; passive integrations must use `inspect_project_doctor_passive`.
pub fn inspect_project_doctor(path: &Path) -> Result<ProjectDoctorReport, CatalogError> {
    inspect(path, ProbeMode::Runtime)
}

/// Bounded project metadata snapshot for integrations that cannot execute
/// commands, read inherited environment values, inspect processes, or bind
/// sockets. Runtime/tool/Git/port observations are explicitly not checked.
pub fn inspect_project_doctor_passive(path: &Path) -> Result<ProjectDoctorReport, CatalogError> {
    inspect(path, ProbeMode::Passive)
}

/// What can be told without starting anything: whether the tools are there, and
/// what the files say. For looking across a whole library.
pub(crate) fn inspect_project_presence(path: &Path) -> Result<ProjectDoctorReport, CatalogError> {
    inspect(path, ProbeMode::Presence)
}

fn inspect(path: &Path, mode: ProbeMode) -> Result<ProjectDoctorReport, CatalogError> {
    let root = canonical_directory(path)?;
    let stacks = detect::detect(&root)
        .map(|detection| detection.stacks)
        .unwrap_or_default();
    let manifests = Manifests::read(&root);
    let lockfiles = lockfiles(&root);
    let manager = manifests
        .package
        .as_ref()
        .map(|package| resolve_package_manager(package, &lockfiles));
    let manager_issue = manager.as_ref().and_then(|m| m.as_ref().err().cloned());
    let manager = manager.and_then(Result::ok).flatten();
    let required_env_names = collect_required_env_names(&root);
    let checks = vec![
        tools_check(
            &root,
            mode,
            &manifests,
            manager.as_deref(),
            manager_issue.as_deref(),
        ),
        dependency_check(
            &root,
            &manifests,
            &lockfiles,
            manager.as_deref(),
            manager_issue.as_deref(),
        ),
        environment_check(&required_env_names),
        ports_check(&root, mode, manifests.package.as_ref()),
        docker_check(&root, mode),
        git_check(&root, mode),
    ];
    let overall_state = ["fail", "unknown", "warn"]
        .into_iter()
        .find(|state| checks.iter().any(|check| check.state == *state))
        .unwrap_or("pass")
        .to_string();
    Ok(ProjectDoctorReport {
        project_root: root.to_string_lossy().into_owned(),
        project_name: folder_name(&root),
        stacks,
        component_count: detect::nested_projects(&root).len(),
        required_env_names,
        overall_state,
        checks,
    })
}

#[cfg(all(test, unix))]
mod tests;
