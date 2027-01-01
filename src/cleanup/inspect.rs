//! Deciding whether one folder is safe to offer.

use super::*;

pub(super) fn mount_points() -> Vec<PathBuf> {
    platform::mount_points()
}

pub(super) fn holds_mount(path: &Path) -> bool {
    mount_points().iter().any(|mount| mount.starts_with(path))
}

pub(super) struct Measure {
    /// Disk space that deleting the tree would free.
    pub(super) bytes: u64,
    pub(super) digest: String,
    pub(super) blocker: Option<String>,
}

pub(super) fn sensitive_output(name: &OsStr) -> bool {
    let name = name.to_string_lossy().to_ascii_lowercase();
    name == ".env"
        || name.starts_with(".env.")
        || crate::workshop::database_file(&name)
        || [".jks", ".keystore", ".pem", ".key"]
            .iter()
            .any(|suffix| name.ends_with(suffix))
}

/// Walk a tree without following symlinks, adding up what it occupies.
pub(super) fn measure(root: &Path, build_output: bool) -> Measure {
    let mut digest = Sha256::new();
    let mut bytes = 0u64;
    let mut entries = 0usize;
    let mut blocker: Option<String> = None;
    let block = |reason: String, blocker: &mut Option<String>| {
        blocker.get_or_insert(reason);
    };
    // Hard-linked files free space only when every link is inside the tree.
    let mut links: HashMap<(u64, u64), (u64, u64, u64)> = HashMap::new();
    let device = fs::symlink_metadata(root)
        .map(|metadata| metadata.dev())
        .ok();
    if holds_mount(root) {
        block("contains a mounted filesystem".into(), &mut blocker);
    }
    let mut stack = vec![root.to_path_buf()];
    'walk: while let Some(directory) = stack.pop() {
        let listing =
            fs::read_dir(&directory).and_then(|entries| entries.collect::<Result<Vec<_>, _>>());
        let mut listing = match listing {
            Ok(listing) => listing,
            Err(error) => {
                block(
                    format!("could not be fully inspected: {error}"),
                    &mut blocker,
                );
                continue;
            }
        };
        listing.sort_by_key(|entry| entry.file_name());
        for entry in listing {
            entries += 1;
            if entries > MAX_ENTRIES {
                block("too many files to inspect safely".into(), &mut blocker);
                break 'walk;
            }
            let path = entry.path();
            let metadata = match fs::symlink_metadata(&path) {
                Ok(metadata) => metadata,
                Err(error) => {
                    block(
                        format!("could not be fully inspected: {error}"),
                        &mut blocker,
                    );
                    continue;
                }
            };
            digest.update(path.as_os_str().as_bytes());
            for value in [
                metadata.ino(),
                metadata.mode() as u64,
                metadata.len(),
                metadata.mtime() as u64,
                metadata.mtime_nsec() as u64,
            ] {
                digest.update(value.to_le_bytes());
            }
            let name = entry.file_name();
            if name == ".git" {
                block("contains a nested Git repository".into(), &mut blocker);
            }
            // Installed packages ship certificates and test data, so dependency
            // folders are only checked for databases someone left at the top.
            let at_top = path.parent() == Some(root);
            if !metadata.is_dir()
                && (build_output && sensitive_output(&name)
                    || at_top
                        && crate::workshop::database_file(
                            &name.to_string_lossy().to_ascii_lowercase(),
                        ))
            {
                block(
                    format!(
                        "contains {}, which may be data or a secret",
                        name.to_string_lossy()
                    ),
                    &mut blocker,
                );
            }
            if Some(metadata.dev()) != device {
                block("spans more than one filesystem".into(), &mut blocker);
                continue;
            }
            let size = metadata.blocks() * 512;
            if metadata.is_dir() {
                bytes = bytes.saturating_add(size);
                stack.push(path);
            } else if metadata.nlink() > 1 {
                let link = links.entry((metadata.dev(), metadata.ino())).or_insert((
                    size,
                    0,
                    metadata.nlink(),
                ));
                link.1 += 1;
            } else {
                bytes = bytes.saturating_add(size);
            }
        }
    }
    bytes = links
        .values()
        .filter(|(_, seen, total)| seen >= total)
        .fold(bytes, |sum, (size, _, _)| sum.saturating_add(*size));
    Measure {
        bytes,
        digest: hex_bytes(&digest.finalize()),
        blocker,
    }
}

pub(super) fn has_manifest(directory: &Path, artifact: &Artifact) -> bool {
    artifact
        .manifests
        .iter()
        .any(|name| is_regular_file(&directory.join(name)))
}

pub(super) fn git_objection(path: &Path, artifact: &Artifact) -> Option<String> {
    let parent = path.parent()?;
    let repository = match Repository::containing(parent) {
        Some(Some(repository)) => repository,
        Some(None) => return Some("Git could not be read, so tracking is unknown".into()),
        None => {
            return may_hold_own_files(path, artifact)
                .then(|| "there is no Git repository to confirm this is generated".into());
        }
    };
    // An outer repository can track files inside a nested one.
    for outer in Repository::enclosing(parent) {
        let tracked = outer.and_then(|outer| outer.tracks_anything_under(path));
        match tracked {
            Some(false) => {}
            Some(true) => return Some("contains files tracked by Git".into()),
            None => return Some("Git could not confirm that nothing here is tracked".into()),
        }
    }
    if !may_hold_own_files(path, artifact) {
        None
    } else if repository.ignores_directory(path) != Some(true) {
        Some("Git does not ignore this folder, so it may hold your own files".into())
    } else if repository.has_unignored_under(path) != Some(false) {
        Some("contains files that Git does not ignore, so they may be your own".into())
    } else {
        None
    }
}

/// Whether the folder's name alone does not show that a tool made what is in it.
/// Maven has a `target` like Cargo's, but leaves no marker in it.
fn may_hold_own_files(path: &Path, artifact: &Artifact) -> bool {
    match artifact.rule {
        Rule::BuildOutput => true,
        Rule::CargoTarget => !has_cache_marker(path),
        Rule::ToolOwned | Rule::Marker(_) => false,
    }
}

pub(super) fn has_cache_marker(path: &Path) -> bool {
    ["CACHEDIR.TAG", ".rustc_info.json"]
        .iter()
        .any(|name| is_regular_file(&path.join(name)))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    Full,
    Passive,
}

pub(super) fn inspect_candidate(
    root: &Path,
    path: &Path,
    artifact: &Artifact,
    mode: Mode,
) -> Option<CleanupItem> {
    let metadata = fs::symlink_metadata(path).ok()?;
    let relative_path = path.strip_prefix(root).ok()?.to_str()?.to_string();
    let (bytes, digest, reason) = if metadata.file_type().is_symlink() {
        (
            0,
            String::new(),
            Some("symlinked artifact is never eligible for cleanup".to_string()),
        )
    } else if !metadata.is_dir() {
        (
            metadata.len(),
            String::new(),
            Some("known artifact name is not a directory".to_string()),
        )
    } else {
        let measured = measure(path, may_hold_own_files(path, artifact));
        let parent = path.parent()?;
        let reason = measured.blocker.or_else(|| {
            if !has_manifest(parent, artifact) {
                return Some("no matching manifest beside it, so it may not be generated".into());
            }
            if let Rule::Marker(markers) = artifact.rule {
                if !markers.iter().any(|m| is_regular_file(&path.join(m))) {
                    return Some("lacks the marker its tool would have written".into());
                }
            }
            match mode {
                Mode::Passive => Some("passive preview: Git tracking was not checked".into()),
                Mode::Full => git_objection(path, artifact),
            }
        });
        (measured.bytes, measured.digest, reason)
    };
    Some(CleanupItem {
        path: path.to_string_lossy().into_owned(),
        relative_path,
        category: if reason.is_some() {
            "uncertain"
        } else {
            "regenerable"
        }
        .into(),
        reason: reason.unwrap_or_else(|| "regenerable and not tracked by Git".into()),
        estimated_bytes: bytes,
        metadata_fingerprint: format!("{}:{}:{digest}", metadata.dev(), metadata.ino()),
        regeneration_note: artifact.note.into(),
    })
}

pub(super) fn protected_items(root: &Path) -> Vec<CleanupItem> {
    PROTECTED_MARKERS
        .iter()
        .filter_map(|name| {
            let path = root.join(name);
            let metadata = fs::symlink_metadata(&path).ok()?;
            Some(CleanupItem {
                path: path.to_string_lossy().into_owned(),
                relative_path: name.to_string(),
                category: "protected".into(),
                reason: "protected project, secret, or catalog marker; never cleaned".into(),
                estimated_bytes: if metadata.is_file() {
                    metadata.len()
                } else {
                    0
                },
                metadata_fingerprint: format!("{}:{}", metadata.dev(), metadata.ino()),
                regeneration_note: "Not applicable; this path is protected.".into(),
            })
        })
        .collect()
}
