//! The apps found inside a project.

use super::*;

impl Catalog {
    pub(super) fn component_by_root(&self, root: &str) -> Result<Component, CatalogError> {
        Ok(self.connection.query_row(
            "SELECT id, project_id, name, root, stacks_json, evidence_json FROM components WHERE root = ?1",
            [root],
            row_to_component,
        )?)
    }

    pub(super) fn store_component(
        &self,
        project_id: &str,
        name: &str,
        root: &Path,
        rename: bool,
    ) -> Result<(), CatalogError> {
        let detection = detect::detect(root).unwrap_or_else(|| detect::Detection {
            stacks: Vec::new(),
            evidence: vec!["manual component".to_string()],
        });
        let root = root.to_string_lossy();
        self.connection.execute(
            "INSERT INTO components (id, project_id, name, root, stacks_json, evidence_json, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(root) DO UPDATE SET
                 name = CASE WHEN ?8 THEN excluded.name ELSE components.name END,
                 stacks_json = excluded.stacks_json, evidence_json = excluded.evidence_json
             WHERE ?8 OR (stacks_json, evidence_json) IS NOT (excluded.stacks_json, excluded.evidence_json)",
            params![
                stable_id(&format!("component:{project_id}:{root}")),
                project_id,
                name,
                root,
                to_json(&detection.stacks)?,
                to_json(&detection.evidence)?,
                now_seconds(),
                rename,
            ],
        )?;
        Ok(())
    }

    pub fn add_component(
        &mut self,
        project_id: &str,
        name: &str,
        root: &Path,
    ) -> Result<Component, CatalogError> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 120 {
            return Err(invalid("component name must contain 1–120 characters"));
        }
        let project_root = PathBuf::from(self.project_root(project_id)?);
        let canonical = canonical_directory(root)?;
        if !canonical.starts_with(&project_root) || canonical == project_root {
            return Err(invalid_path(
                "component folder must be inside the project root",
            ));
        }
        let elsewhere: bool = self.connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM components WHERE root = ?1 AND project_id != ?2)",
            params![canonical.to_string_lossy(), project_id],
            |row| row.get(0),
        )?;
        if elsewhere {
            return Err(invalid(
                "that folder is already an app of another project in your library",
            ));
        }
        self.connection.execute(
            "DELETE FROM removed_components WHERE project_id = ?1 AND root = ?2",
            params![project_id, canonical.to_string_lossy()],
        )?;
        self.store_component(project_id, name, &canonical, true)?;
        self.component_by_root(&canonical.to_string_lossy())
    }

    /// Record nested apps. Names the user chose and components they removed
    /// are respected.
    pub(super) fn discover_components(
        &mut self,
        project_id: &str,
        root: &Path,
    ) -> Result<(), CatalogError> {
        let existing = self
            .get_project(project_id)?
            .map(|detail| detail.components)
            .unwrap_or_default();
        for component in existing {
            if !Path::new(&component.root).is_dir() {
                self.connection
                    .execute("DELETE FROM components WHERE id = ?1", [component.id])?;
            }
        }
        for candidate in detect::nested_projects(root) {
            let removed: bool = self.connection.query_row(
                "SELECT EXISTS(SELECT 1 FROM removed_components WHERE project_id = ?1 AND root = ?2)",
                params![project_id, candidate.to_string_lossy()],
                |row| row.get(0),
            )?;
            if !removed {
                self.store_component(project_id, &folder_name(&candidate), &candidate, false)?;
            }
        }
        Ok(())
    }

    /// Point a nested app at another folder inside its project.
    pub fn move_component(
        &mut self,
        component_id: &str,
        folder: &Path,
    ) -> Result<Component, CatalogError> {
        let (project_id, name): (String, String) = self
            .connection
            .query_row(
                "SELECT project_id, name FROM components WHERE id = ?1",
                [component_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?
            .ok_or_else(|| invalid("component does not exist"))?;
        let added = self.add_component(&project_id, &name, folder)?;
        if added.id != component_id {
            self.connection
                .execute("DELETE FROM components WHERE id = ?1", [component_id])?;
        }
        Ok(added)
    }

    pub fn merge_component(&mut self, component_id: &str) -> Result<bool, CatalogError> {
        self.connection.execute(
            "INSERT OR IGNORE INTO removed_components (project_id, root)
             SELECT project_id, root FROM components WHERE id = ?1",
            [component_id],
        )?;
        Ok(self
            .connection
            .execute("DELETE FROM components WHERE id = ?1", [component_id])?
            > 0)
    }
}
