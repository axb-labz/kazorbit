//! Advisory, read-only release-readiness scan.

use crate::detect::parse_cargo_manifest;
use crate::doctor::valid_env_name;
use crate::redact::names_a_secret;
use crate::{canonical_directory, folder_name, invalid, invalid_path};
use crate::{is_regular_file, safe_manifest_text, CatalogError};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

mod files;
mod project;
mod summary;
mod templates;
mod types;
use files::*;
use project::*;
pub(crate) use summary::can_start;
use summary::*;
pub use templates::preview_release_diff;
use templates::*;
use types::*;
pub use types::{ReleaseFinding, ReleaseReadinessReport, ReleaseTemplate};

/// Inspect only bounded release metadata. This function never reads `.env`,
/// never writes a project file, and never treats a clean advisory scan as proof
/// that a project contains no secrets.
pub fn inspect_release_readiness(path: &Path) -> Result<ReleaseReadinessReport, CatalogError> {
    inspect_release_readiness_without(path, &[])
}

/// The same, reading nothing in the `hidden` folders.
pub(crate) fn inspect_release_readiness_without(
    path: &Path,
    hidden: &[PathBuf],
) -> Result<ReleaseReadinessReport, CatalogError> {
    let root = canonical_directory(path)?;
    let project_name = folder_name(&root);
    let mut findings = Vec::new();

    let readme = find_document(&root, &["readme"]);
    findings.push(file_finding(
        "readme",
        "README",
        &root,
        readme.as_deref(),
        "README found.",
        "Add a README: what it is, how to set it up, how to run it.",
    ));
    let license = find_document(&root, &["license", "licence", "copying", "unlicense"]);
    findings.push(file_finding(
        "license",
        "Licence",
        &root,
        license.as_deref(),
        "Licence file found.",
        "No licence file, so others have no permission to reuse the code. Choose one and add it as LICENSE.",
    ));
    findings.push(contributing_finding(&root, readme.as_deref(), hidden));
    let ignore = root.join(".gitignore");
    findings.push(file_finding(
        "ignore-rules",
        "Ignore rules",
        &root,
        fs::symlink_metadata(&ignore)
            .is_ok()
            .then_some(&ignore)
            .map(PathBuf::as_path),
        "A .gitignore is in place.",
        "Add a .gitignore so build output and secrets stay out of Git.",
    ));

    let templates: Vec<PathBuf> = crate::ENV_TEMPLATES
        .iter()
        .map(|name| root.join(name))
        .filter(|path| fs::symlink_metadata(path).is_ok())
        .collect();
    let (environment, secrets) = example_environment(&templates);
    // A project that uses no environment file does not need an example of one.
    let uses_environment = [".env", ".env.local"]
        .iter()
        .any(|name| fs::symlink_metadata(root.join(name)).is_ok());
    if !templates.is_empty() || uses_environment {
        findings.push(environment);
    }
    findings.push(secret_finding(templates.is_empty(), secrets));

    let manifests = Manifests::read(&root);
    findings.push(scripts_finding(&root, &manifests));
    findings.push(ci_finding(&root, hidden));
    findings.push(version_finding(&root, &manifests, hidden));

    let mut templates = release_templates(&project_name, &findings);
    // Only offer a file that can be written without replacing someone's work.
    templates.retain(|template| can_start(&root.join(&template.path)));
    let overall_state = overall_state(&findings);
    let report_text = report_text(&root, &project_name, &overall_state, &findings);
    Ok(ReleaseReadinessReport {
        project_root: root.to_string_lossy().into_owned(),
        project_name,
        overall_state,
        findings,
        templates,
        report_text,
    })
}

/// Whether a path below the project really is below it, and may be read.
fn readable(root: &Path, relative: &str, hidden: &[PathBuf]) -> bool {
    crate::platform::canonicalize(root.join(relative)).is_ok_and(|path| {
        path.starts_with(root) && !hidden.iter().any(|folder| path.starts_with(folder))
    })
}

#[cfg(test)]
mod tests;
