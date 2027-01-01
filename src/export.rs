//! A clean copy of a project's folder to hand to someone else: no secrets, Git
//! history, dependencies or build output. The same walk plans and copies.

use crate::redact::redact_line;
use crate::security::holds_private_key;
use crate::workshop::{copy_tree, Copied, Rules};
use crate::{canonical_directory, invalid, invalid_path, CatalogError};
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};

const SHOWN: usize = 200;

const EXPORT: Rules = Rules {
    max_files: 100_000,
    max_bytes: 2_000_000_000,
    max_depth: 64,
    too_large: "too large to export (over 100,000 files or 2 GB without dependencies)",
    withhold: Some(withheld),
};

/// Private keys whatever they are called, and logins kept under an ordinary name.
fn withheld(path: &Path, bytes: u64) -> bool {
    path.ends_with(".docker/config.json")
        || path.ends_with(".gem/credentials")
        || path.ends_with(".cargo/credentials")
        || holds_private_key(path, bytes)
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ExportPlan {
    pub files: usize,
    pub bytes: u64,
    /// Relative to the project; the first of them in order.
    pub left_out: Vec<String>,
    pub left_out_total: usize,
    pub too_large: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ExportReceipt {
    pub destination: String,
    pub files: usize,
    pub bytes: u64,
}

fn plan(root: &Path, rules: &Rules) -> Result<ExportPlan, CatalogError> {
    let mut done = Copied::default();
    copy_tree(root, None, rules, &mut done, 0)?;
    let mut left_out: Vec<String> = done
        .left_out
        .iter()
        .map(|path| {
            let parts: Vec<String> = path
                .strip_prefix(root)
                .unwrap_or(path)
                .components()
                .map(|part| part.as_os_str().to_string_lossy().into_owned())
                .collect();
            redact_line(&parts.join("/"))
        })
        .collect();
    left_out.sort();
    let left_out_total = left_out.len();
    left_out.truncate(SHOWN);
    Ok(ExportPlan {
        files: done.files,
        bytes: done.bytes,
        left_out,
        left_out_total,
        too_large: done.too_large,
    })
}

pub fn export_plan(root: &Path) -> Result<ExportPlan, CatalogError> {
    plan(&canonical_directory(root)?, &EXPORT)
}

/// Whether `folder` is `root` or lies inside it, however either is spelled.
fn within(folder: &Path, root: &Path) -> bool {
    if folder.starts_with(root) {
        return true;
    }
    // Where names ignore case, two spellings are still one folder.
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let identity = |path: &Path| fs::metadata(path).ok().map(|m| (m.dev(), m.ino()));
        let wanted = identity(root);
        wanted.is_some() && folder.ancestors().any(|above| identity(above) == wanted)
    }
    #[cfg(not(unix))]
    false
}

/// The full path of a folder to be made.
fn target(root: &Path, destination: &Path) -> Result<PathBuf, CatalogError> {
    if !destination.is_absolute() {
        return Err(invalid_path("choose a full path for the copy"));
    }
    let (Some(parent), Some(name)) = (destination.parent(), destination.file_name()) else {
        return Err(invalid_path("choose a new folder name for the copy"));
    };
    let parent = canonical_directory(parent)?;
    if within(&parent, root) {
        return Err(invalid_path("the copy cannot be made inside the project"));
    }
    Ok(parent.join(name))
}

fn export(root: &Path, destination: &Path, rules: &Rules) -> Result<ExportReceipt, CatalogError> {
    let root = canonical_directory(root)?;
    let target = target(&root, destination)?;
    if target.symlink_metadata().is_ok() {
        return Err(invalid("that destination already exists"));
    }
    // Found out before anything is written.
    if plan(&root, rules)?.too_large {
        return Err(invalid(rules.too_large));
    }
    // Only a folder made here is ever removed again.
    fs::create_dir(&target)?;
    let mut done = Copied::default();
    if let Err(error) = copy_tree(&root, Some(&target), rules, &mut done, 0) {
        let _ = fs::remove_dir_all(&target);
        return Err(error);
    }
    Ok(ExportReceipt {
        destination: target.display().to_string(),
        files: done.files,
        bytes: done.bytes,
    })
}

pub fn export_project(root: &Path, destination: &Path) -> Result<ExportReceipt, CatalogError> {
    export(root, destination, &EXPORT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_over_the_limit_is_refused_and_leaves_nothing() {
        let base = std::env::temp_dir().join(crate::unique_id("export-limit"));
        let root = base.join("project");
        fs::create_dir_all(&root).unwrap();
        for name in ["a", "b", "c"] {
            fs::write(root.join(name), name).unwrap();
        }
        let small = Rules {
            max_files: 2,
            ..EXPORT
        };
        let root = canonical_directory(&root).unwrap();
        let planned = plan(&root, &small).unwrap();
        assert!(planned.too_large && planned.files == 3, "{planned:?}");
        assert!(export(&root, &base.join("copy"), &small).is_err());
        assert!(!base.join("copy").exists());
        fs::remove_dir_all(base).unwrap();
    }
}
