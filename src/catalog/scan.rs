//! Importing a folder of projects.

use super::*;

pub(super) const DEFAULT_MAX_DEPTH: usize = 4;

impl Catalog {
    pub fn scan_root(
        &mut self,
        root: &Path,
        max_depth: Option<usize>,
        exclusions: &[String],
    ) -> Result<ScanReport, CatalogError> {
        let cancel = AtomicBool::new(false);
        self.scan_root_with_cancel(root, max_depth, exclusions, &cancel)
    }

    pub fn scan_root_with_cancel(
        &mut self,
        root: &Path,
        max_depth: Option<usize>,
        exclusions: &[String],
        cancel: &AtomicBool,
    ) -> Result<ScanReport, CatalogError> {
        self.scan_with_progress(root, max_depth, exclusions, cancel, |_| {})
    }

    pub(super) fn scan_with_progress<F>(
        &mut self,
        root: &Path,
        max_depth: Option<usize>,
        exclusions: &[String],
        cancel: &AtomicBool,
        mut on_progress: F,
    ) -> Result<ScanReport, CatalogError>
    where
        F: FnMut(ScanProgress),
    {
        let canonical_root = canonical_directory(root)?;
        let mut walk = Walk {
            max_depth: max_depth.unwrap_or(DEFAULT_MAX_DEPTH).min(8),
            exclusions: DEFAULT_EXCLUSIONS
                .iter()
                .map(|name| name.to_string())
                .chain(exclusions.iter().cloned())
                .collect(),
            cancel,
            candidates: Vec::new(),
            skipped: Vec::new(),
        };
        walk.run(&canonical_root)?;
        let mut candidates = walk.candidates;
        let mut skipped = walk.skipped;
        candidates.sort();
        candidates.dedup();
        let candidate_count = candidates.len();
        let mut projects = Vec::new();
        let mut dismissed = 0;
        for candidate in candidates {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            std::thread::yield_now();
            let was_removed: bool = self.connection.query_row(
                "SELECT EXISTS(SELECT 1 FROM removed_projects WHERE root = ?1)",
                [candidate.to_string_lossy()],
                |row| row.get(0),
            )?;
            if was_removed {
                dismissed += 1;
                continue;
            }
            match self.add_folder(&candidate) {
                Ok(project) => {
                    projects.push(project);
                    on_progress(ScanProgress {
                        candidates: candidate_count,
                        imported: projects.len(),
                    });
                }
                Err(error @ CatalogError::Sql(_)) => return Err(error),
                Err(error) => skipped.push(format!("skipped: {} ({error})", candidate.display())),
            }
        }
        projects.sort_by_key(|project| project.name.to_lowercase());
        let canceled = cancel.load(Ordering::Relaxed);
        if canceled {
            skipped.push("scan canceled".to_string());
        }
        Ok(ScanReport {
            projects,
            skipped,
            removed: dismissed,
            canceled,
        })
    }
}
