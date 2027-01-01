//! What is read from a project's folder to answer about it.

use super::*;

pub(super) fn within(folders: &[PathBuf], path: &str) -> bool {
    folders
        .iter()
        .any(|folder| Path::new(path).starts_with(folder))
}

/// Whether a command runs in one of `folders`, or mentions the name of one. Its
/// own name often comes from that folder, so such a service is left out whole. A
/// command can reach a folder in too many ways to follow, as in `../app`,
/// `-v ./app:/app` or `cd app && …`, so the name alone is enough.
pub(super) fn works_in(folders: &[PathBuf], cwd: &str, executable: &str, args: &[String]) -> bool {
    let names: Vec<String> = folders
        .iter()
        .filter_map(|folder| folder.file_name())
        .map(|name| name.to_string_lossy().to_lowercase())
        .collect();
    let mentions = |text: &str| {
        let text = text.to_lowercase();
        let part = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_');
        names.iter().any(|name| {
            text.match_indices(name.as_str()).any(|(at, _)| {
                !text[..at].ends_with(part) && !text[at + name.len()..].starts_with(part)
            })
        })
    };
    within(folders, cwd) || mentions(executable) || args.iter().any(|arg| mentions(arg))
}

pub(super) fn project_health(
    project: &Project,
    hidden: &[PathBuf],
) -> Result<ProjectDoctorReport, RequestError> {
    let root = project_root(project)?;
    crate::inspect_project_doctor_passive_without(&root, hidden).map_err(Into::into)
}

pub(super) fn release_readiness(
    project: &Project,
    hidden: &[PathBuf],
) -> Result<ReleaseReadinessReport, RequestError> {
    let root = project_root(project)?;
    crate::release::inspect_release_readiness_without(&root, hidden).map_err(Into::into)
}

pub(super) fn cleanup_preview(
    project: &Project,
    hidden: &[PathBuf],
) -> Result<CleanupPlan, RequestError> {
    let root = project_root(project)?;
    let mut plan = crate::preview_cleanup_passive(&root)?;
    for items in [&mut plan.items, &mut plan.uncertain, &mut plan.protected] {
        items.retain(|item| !within(hidden, &item.path));
    }
    // It covers what was just taken out, and an agent has no use for it.
    plan.fingerprint.clear();
    Ok(plan)
}

/// The project's folder, if it is still the folder that was catalogued.
pub(super) fn project_root(project: &Project) -> Result<PathBuf, RequestError> {
    let root = Path::new(&project.root);
    let metadata = std::fs::symlink_metadata(root)
        .map_err(|error| RequestError::internal(format!("project folder: {error}")))?;
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Err(RequestError::invalid_params(
            "the project folder must remain a regular directory",
        ));
    }
    let canonical = crate::canonicalize(root)
        .map_err(|error| RequestError::internal(format!("project folder: {error}")))?;
    if canonical != root {
        return Err(RequestError::invalid_params(
            "the project folder changed outside its catalog scope",
        ));
    }
    Ok(canonical)
}

pub(super) fn not_checked_git_status() -> GitStatus {
    GitStatus {
        state: "not-checked".into(),
        branch: None,
        dirty: None,
    }
}

pub(super) fn redact_and_bound_logs(lines: &[String], limit: usize) -> Vec<String> {
    let kept = limit.min(MAX_LOG_LINES).min(lines.len());
    // Read from the start, so a key that began earlier is still recognised.
    let mut hidden = redact_lines(lines.iter().map(String::as_str));
    hidden
        .split_off(lines.len() - kept)
        .iter()
        .map(|line| line.chars().take(MAX_LOG_LINE_CHARS).collect())
        .collect()
}
