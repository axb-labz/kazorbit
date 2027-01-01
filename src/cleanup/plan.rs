//! Building the plan the person reviews before anything moves.

use super::*;

/// Artifact directories at the root and in nested apps.
pub(super) fn find_candidates(root: &Path) -> Vec<(PathBuf, &'static Artifact)> {
    let mut found = Vec::new();
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    let mut visited = 0;
    while let Some((directory, depth)) = stack.pop() {
        visited += 1;
        let Ok(entries) = fs::read_dir(&directory) else {
            continue;
        };
        if visited > 20_000 {
            break;
        }
        for entry in entries.flatten() {
            let name = entry.file_name();
            if let Some(artifact) = artifact_named(&name) {
                // A nested folder without a manifest may well be source code.
                if depth == 0 || has_manifest(&directory, artifact) {
                    found.push((entry.path(), artifact));
                    continue;
                }
                // What is inside is a tool's: a package's own `dist` came with it
                // and no build of this project would bring it back.
                if matches!(artifact.rule, Rule::ToolOwned | Rule::Marker(_)) {
                    continue;
                }
            }
            let hidden = name.as_bytes().starts_with(b".");
            if !hidden && depth < MAX_DEPTH && entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                stack.push((entry.path(), depth + 1));
            }
        }
    }
    found.sort_by(|left, right| left.0.cmp(&right.0));
    found
}

pub(super) fn build_plan(path: &Path, mode: Mode) -> Result<CleanupPlan, CatalogError> {
    let root = canonical_directory(path)?;
    let (items, uncertain): (Vec<_>, Vec<_>) = find_candidates(&root)
        .into_iter()
        .filter_map(|(path, artifact)| inspect_candidate(&root, &path, artifact, mode))
        .partition(|item| item.category == "regenerable");
    let protected = protected_items(&root);
    let created_at = now_seconds();
    let encoded = serde_json::to_vec(&(root.to_string_lossy(), &items, &protected, &uncertain))
        .map_err(|error| invalid(format!("could not fingerprint cleanup plan: {error}")))?;
    Ok(CleanupPlan {
        project_root: root.to_string_lossy().into_owned(),
        created_at,
        expires_at: created_at + PLAN_TTL_SECONDS,
        fingerprint: hex_bytes(&Sha256::digest(encoded)),
        items,
        protected,
        uncertain,
    })
}

pub(super) type Authorizations = Mutex<HashSet<(String, i64, i64)>>;

pub(super) fn authorizations() -> std::sync::MutexGuard<'static, HashSet<(String, i64, i64)>> {
    static STORE: OnceLock<Authorizations> = OnceLock::new();
    STORE
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Build a short-lived plan. Only a plan previewed in this process can later be
/// executed.
pub fn preview_cleanup(path: &Path) -> Result<CleanupPlan, CatalogError> {
    let plan = build_plan(path, Mode::Full)?;
    let mut store = authorizations();
    let cutoff = now_seconds() - PLAN_TTL_SECONDS - 60;
    store.retain(|(_, _, expires_at)| *expires_at >= cutoff);
    store.insert((plan.fingerprint.clone(), plan.created_at, plan.expires_at));
    Ok(plan)
}

/// How much could be cleared, and from which folders, without authorizing it.
pub(crate) fn reclaimable(path: &Path) -> Option<(u64, Vec<String>)> {
    let plan = build_plan(path, Mode::Full).ok()?;
    let bytes = plan.items.iter().map(|item| item.estimated_bytes).sum();
    let folders = plan
        .items
        .into_iter()
        .map(|item| item.relative_path)
        .collect();
    Some((bytes, folders))
}

/// The same observation without running Git or storing an authorization, so a
/// passive integration can neither execute anything nor enable a later cleanup.
pub fn preview_cleanup_passive(path: &Path) -> Result<CleanupPlan, CatalogError> {
    build_plan(path, Mode::Passive)
}
