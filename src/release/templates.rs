//! Starting files that can be added, and previewing a change.

use super::*;

pub(super) const RELEASE_TEMPLATE_MAX_BYTES: usize = 256 * 1024;

pub(super) const RELEASE_TEMPLATE_PATHS: &[&str] = &[
    "README.md",
    "CONTRIBUTING.md",
    ".gitignore",
    ".env.example",
    ".github/workflows/ci.yml",
];

pub(super) fn release_templates(
    project_name: &str,
    findings: &[ReleaseFinding],
) -> Vec<ReleaseTemplate> {
    findings
        .iter()
        .filter(|finding| matches!(finding.state.as_str(), "missing" | "invalid"))
        .filter_map(|finding| {
            let (path, content) = match finding.id.as_str() {
                "readme" => ("README.md", format!("# {project_name}\n\n## Overview\nDescribe what this project does.\n\n## Setup\nList safe local setup steps.\n\n## Checks\nList the exact test and build commands.\n")),
                "contributing" => ("CONTRIBUTING.md", "# Contributing\n\n## Before opening a change\nRun the focused tests, full suite, formatter, and build checks.\n\n## Review\nExplain behavior, verification, and known limitations.\n".into()),
                "ignore-rules" => (".gitignore", "/target/\n/dist/\n/node_modules/\n.env\n.env.*\n!.env.example\n".into()),
                "example-env" => (".env.example", "# Safe variable names only; provide real values outside the repository.\nAPP_PORT=\n".into()),
                "ci" => (".github/workflows/ci.yml", "name: CI\n\non:\n  push:\n  pull_request:\n\njobs:\n  checks:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v4\n      - run: echo \"Add the owner-approved test and build commands\"\n".into()),
                _ => return None,
            };
            Some(ReleaseTemplate {
                path: path.into(),
                content,
            })
        })
        .collect()
}

pub(super) fn validate_release_template_path(relative_path: &str) -> Result<PathBuf, CatalogError> {
    if !RELEASE_TEMPLATE_PATHS.contains(&relative_path) {
        return Err(invalid_path(
            "release template path is not allowlisted or contains traversal",
        ));
    }
    Ok(PathBuf::from(relative_path))
}

/// Produce a unified-style diff for an editable release template. The project
/// is read-only: this helper never creates, truncates, or renames a file.
pub fn preview_release_diff(
    path: &Path,
    relative_path: &str,
    proposed_content: &str,
) -> Result<String, CatalogError> {
    let root = canonical_directory(path)?;
    let relative = validate_release_template_path(relative_path)?;
    if proposed_content.len() > RELEASE_TEMPLATE_MAX_BYTES {
        return Err(invalid("release template exceeds bounded size"));
    }
    let target = root.join(&relative);
    // A symlinked parent directory must not lead the preview out of the project.
    let parent = target.parent().unwrap_or(&root);
    if parent.exists() && !crate::platform::canonicalize(parent)?.starts_with(&root) {
        return Err(invalid_path("release template target leaves the project"));
    }
    let old = match fs::symlink_metadata(&target) {
        Ok(metadata) if metadata.file_type().is_file() => {
            safe_manifest_text(&target).unwrap_or_default()
        }
        Ok(_) => return Err(invalid("release template target is not a regular file")),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(error.into()),
    };
    let mut diff = format!("--- a/{relative_path}\n+++ b/{relative_path}\n");
    if old == proposed_content {
        diff.push_str("@@ no changes @@\n");
        return Ok(diff);
    }
    diff.push_str("@@\n");
    for (marker, text) in [('-', old.as_str()), ('+', proposed_content)] {
        for line in text.lines() {
            diff.push(marker);
            diff.push_str(line);
            diff.push('\n');
        }
    }
    Ok(diff)
}
