//! Projects: adding, finding, changing and removing them.

use super::*;

impl Catalog {
    /// The project already recorded at this folder, or an id for a new one. A
    /// project that was moved keeps its id, so the folder it left gets another.
    pub(super) fn id_for_folder(&self, root: &str) -> Result<String, CatalogError> {
        let recorded: Option<String> = self
            .connection
            .query_row("SELECT id FROM projects WHERE root = ?1", [root], |row| {
                row.get(0)
            })
            .optional()?;
        if let Some(id) = recorded {
            return Ok(id);
        }
        let id = stable_id(root);
        Ok(if self.project_row(&id)?.is_some() {
            unique_id(root)
        } else {
            id
        })
    }

    /// Whether another project has this folder.
    fn folder_taken(&self, id: &str, folder: &Path) -> Result<bool, CatalogError> {
        Ok(self.connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM projects WHERE root = ?1 AND id != ?2)",
            params![folder.to_string_lossy(), id],
            |row| row.get(0),
        )?)
    }

    /// Point a project at the folder it now lives in. Saved services and nested
    /// apps follow it; nothing on disk is touched.
    pub fn move_project(&mut self, id: &str, folder: &Path) -> Result<Project, CatalogError> {
        let old = PathBuf::from(self.project_root(id)?);
        let new = canonical_directory(folder)?;
        nameable(&new)?;
        if new == old {
            return self.refresh_project(id);
        }
        let new_text = new.to_string_lossy().into_owned();
        if self.folder_taken(id, &new)? {
            return Err(invalid(
                "another project in your library already uses that folder",
            ));
        }
        // A path inside the old folder, as it reads inside the new one.
        let nested = new.starts_with(&old) || old.starts_with(&new);
        let moved = |path: &str| {
            // When one folder holds the other, a path that still leads to
            // something inside the new one was never moved.
            let place = Path::new(path);
            if nested && place.starts_with(&new) && place.exists() {
                return None;
            }
            place.strip_prefix(&old).ok().map(|rest| {
                if rest.as_os_str().is_empty() {
                    new_text.clone()
                } else {
                    new.join(rest).to_string_lossy().into_owned()
                }
            })
        };
        let components = self
            .get_project(id)?
            .map(|detail| detail.components)
            .unwrap_or_default();
        let profiles = self.list_service_profiles(id)?;

        let transaction = self.connection.transaction()?;
        transaction.execute("DELETE FROM removed_projects WHERE root = ?1", [&new_text])?;
        transaction.execute(
            "UPDATE projects SET root = ?1 WHERE id = ?2",
            params![new_text, id],
        )?;
        for mut profile in profiles {
            for service in &mut profile.services {
                let paths = [&mut service.cwd, &mut service.executable]
                    .into_iter()
                    .chain(service.stop.as_mut().map(|stop| &mut stop.executable));
                for path in paths {
                    if let Some(next) = moved(path) {
                        *path = next;
                    }
                }
            }
            transaction.execute(
                "UPDATE service_profiles SET services_json = ?1 WHERE id = ?2",
                params![to_json(&profile.services)?, profile.id],
            )?;
        }
        let mut removed =
            transaction.prepare("SELECT root FROM removed_components WHERE project_id = ?1")?;
        let removed_roots = removed
            .query_map([id], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        drop(removed);
        for root in removed_roots {
            if let Some(next) = moved(&root) {
                transaction.execute(
                    "UPDATE OR REPLACE removed_components SET root = ?1
                     WHERE project_id = ?2 AND root = ?3",
                    params![next, id, root],
                )?;
            }
        }
        for component in components {
            // A project is not one of its own apps.
            if Path::new(&component.root) == new {
                transaction.execute("DELETE FROM components WHERE id = ?1", [&component.id])?;
            } else if let Some(next) = moved(&component.root) {
                transaction.execute(
                    "UPDATE OR REPLACE components SET id = ?1, root = ?2 WHERE id = ?3",
                    params![
                        stable_id(&format!("component:{id}:{next}")),
                        next,
                        component.id
                    ],
                )?;
            }
        }
        transaction.commit()?;
        self.refresh_project(id)
    }

    pub fn add_folder(&mut self, path: &Path) -> Result<Project, CatalogError> {
        let canonical = canonical_directory(path)?;
        // Adding it by hand is asking for it back.
        self.connection.execute(
            "DELETE FROM removed_projects WHERE root = ?1",
            [canonical.to_string_lossy()],
        )?;
        let id = self.add_project(&canonical)?;
        self.discover_components(&id, &canonical)?;
        self.project_row(&id)?
            .ok_or_else(|| invalid("project disappeared after import"))
    }

    /// Re-read a project's stacks, Git state and components. A missing folder
    /// is reported, never removed.
    pub fn refresh_project(&mut self, id: &str) -> Result<Project, CatalogError> {
        self.refresh(id, true)
    }

    /// The same for a project whose services run: its folder is left as recorded.
    pub fn refresh_running_project(&mut self, id: &str) -> Result<Project, CatalogError> {
        self.refresh(id, false)
    }

    fn refresh(&mut self, id: &str, follow: bool) -> Result<Project, CatalogError> {
        let root = PathBuf::from(self.project_root(id)?);
        match crate::platform::canonicalize(&root) {
            Ok(folder) if !folder.is_dir() => {}
            // Reading takes a while. Removed or moved meanwhile, it stays so.
            Ok(folder) if folder == root => {
                if self.update_project(id, &root)? {
                    self.discover_components(id, &root)?;
                }
            }
            // It was moved and a link left in its place, so it is followed.
            Ok(folder) if follow && !self.folder_taken(id, &folder)? => {
                return self.move_project(id, &folder)
            }
            _ => {}
        }
        self.project_row(id)?
            .ok_or_else(|| invalid("project does not exist"))
    }

    pub fn list_projects(
        &self,
        query: Option<&str>,
        lifecycle: Option<&str>,
        sort: SortOrder,
    ) -> Result<Vec<Project>, CatalogError> {
        let mut statement = self
            .connection
            .prepare(&format!("SELECT {PROJECT_COLUMNS} FROM projects"))?;
        let rows = statement.query_map([], row_to_project)?;
        let normalized_query = query.unwrap_or("").trim().to_lowercase();
        let mut projects = Vec::new();
        for row in rows {
            let project = row?;
            let contains = |value: &str| value.to_lowercase().contains(&normalized_query);
            let matches_query = normalized_query.is_empty()
                || contains(&project.name)
                || contains(&project.root)
                || project.stacks.iter().any(|stack| contains(stack))
                || project.tags.iter().any(|tag| contains(tag));
            let matches_lifecycle =
                lifecycle.is_none() || lifecycle == Some(project.lifecycle.as_str());
            if matches_query && matches_lifecycle {
                projects.push(project);
            }
        }
        let by_name = |left: &Project, right: &Project| {
            left.name
                .to_lowercase()
                .cmp(&right.name.to_lowercase())
                .then_with(|| left.id.cmp(&right.id))
        };
        match sort {
            SortOrder::Name => projects.sort_by(by_name),
            SortOrder::Recent => projects.sort_by(|left, right| {
                right
                    .last_opened
                    .unwrap_or(0)
                    .cmp(&left.last_opened.unwrap_or(0))
                    .then_with(|| by_name(left, right))
            }),
        }
        Ok(projects)
    }

    pub fn get_project(&self, id: &str) -> Result<Option<ProjectDetail>, CatalogError> {
        let Some(project) = self.project_row(id)? else {
            return Ok(None);
        };
        // One entry per service, so read-only integrations see everything that
        // can be launched.
        let mut profiles = Vec::new();
        for profile in self.list_service_profiles(id)? {
            let single = profile.services.len() == 1;
            profiles.extend(profile.services.into_iter().map(|service| ProfileEntry {
                id: format!("{}:{}", profile.id, service.id),
                project_id: profile.project_id.clone(),
                name: if single {
                    profile.name.clone()
                } else {
                    format!("{} / {}", profile.name, service.id)
                },
                executable: service.executable,
                args: service.args,
                cwd: service.cwd,
                env_refs: service.env_refs,
            }));
        }
        let mut component_statement = self.connection.prepare(
            "SELECT id, project_id, name, root, stacks_json, evidence_json
             FROM components WHERE project_id = ?1 ORDER BY name COLLATE NOCASE",
        )?;
        let components = component_statement
            .query_map([id], row_to_component)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Some(ProjectDetail {
            project,
            profiles,
            components,
        }))
    }

    pub fn mark_opened(&mut self, id: &str) -> Result<(), CatalogError> {
        self.connection.execute(
            "UPDATE projects SET last_opened = ?1 WHERE id = ?2",
            params![now_seconds(), id],
        )?;
        Ok(())
    }

    pub fn set_lifecycle(&mut self, id: &str, lifecycle: &str) -> Result<(), CatalogError> {
        if !matches!(lifecycle, "active" | "paused" | "archived") {
            return Err(invalid("lifecycle must be active, paused, or archived"));
        }
        self.connection.execute(
            "UPDATE projects SET lifecycle = ?1 WHERE id = ?2",
            params![lifecycle, id],
        )?;
        Ok(())
    }

    pub fn update_metadata(
        &mut self,
        id: &str,
        name: &str,
        tags: &[String],
    ) -> Result<(), CatalogError> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 160 {
            return Err(invalid("name must contain 1–160 characters"));
        }
        self.connection.execute(
            "UPDATE projects SET name = ?1, tags_json = ?2 WHERE id = ?3",
            params![name, to_json(&normalized_tags(tags))?, id],
        )?;
        Ok(())
    }

    pub fn correct_stack(
        &mut self,
        id: &str,
        stack: &str,
        enabled: bool,
    ) -> Result<(), CatalogError> {
        let stack = stack.trim();
        if stack.is_empty() || stack.chars().count() > 80 {
            return Err(invalid("stack correction must contain 1–80 characters"));
        }
        let row = self
            .connection
            .query_row(
                "SELECT stacks_json, evidence_json, manual_stacks_json, hidden_stacks_json
                 FROM projects WHERE id = ?1",
                [id],
                |row| {
                    Ok([
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                    ])
                },
            )
            .optional()?
            .ok_or_else(|| invalid("project does not exist"))?;
        let [mut stacks, mut evidence, mut manual, mut hidden] = row.map(|json| list(&json));
        let note = format!(
            "user correction: {} {stack}",
            if enabled { "added" } else { "removed" }
        );
        evidence.retain(|item| {
            item != &format!("user correction: added {stack}")
                && item != &format!("user correction: removed {stack}")
        });
        evidence.push(note);
        if enabled {
            hidden.retain(|value| value != stack);
            push_unique(&mut stacks, stack);
            push_unique(&mut manual, stack);
        } else {
            stacks.retain(|value| value != stack);
            manual.retain(|value| value != stack);
            push_unique(&mut hidden, stack);
        }
        self.connection.execute(
            "UPDATE projects SET stacks_json = ?1, evidence_json = ?2,
             manual_stacks_json = ?3, hidden_stacks_json = ?4 WHERE id = ?5",
            params![
                to_json(&stacks)?,
                to_json(&evidence)?,
                to_json(&manual)?,
                to_json(&hidden)?,
                id
            ],
        )?;
        Ok(())
    }

    /// Remove a project from the library. No file is touched.
    pub fn remove_project(&mut self, id: &str) -> Result<bool, CatalogError> {
        let transaction = self.connection.transaction()?;
        transaction.execute(
            "INSERT OR IGNORE INTO removed_projects (root) SELECT root FROM projects WHERE id = ?1",
            [id],
        )?;
        let removed = transaction.execute("DELETE FROM projects WHERE id = ?1", [id])? > 0;
        transaction.commit()?;
        Ok(removed)
    }

    /// Read a folder again and keep what was found, unless the project was
    /// removed or moved while it was being read. Says whether it was kept.
    fn update_project(&mut self, id: &str, path: &Path) -> Result<bool, CatalogError> {
        let found = self.read_folder(id, path)?;
        self.keep_found(id, path, &found)
    }

    fn keep_found(&self, id: &str, path: &Path, found: &Found) -> Result<bool, CatalogError> {
        // A row that already says this is left alone: most are, and every write waits for the disk.
        self.connection.execute(
            "UPDATE projects SET stacks_json = ?3, evidence_json = ?4, git_state = ?5, git_branch = ?6,
                 git_dirty = ?7, git_commit_subject = ?8, git_commit_time = ?9
             WHERE id = ?1 AND root = ?2
                 AND (stacks_json, evidence_json, git_state, git_branch, git_dirty, git_commit_subject,
                     git_commit_time) IS NOT (?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                id,
                path.to_string_lossy(),
                to_json(&found.stacks)?,
                to_json(&found.evidence)?,
                found.git_state,
                found.git.branch,
                found.git.dirty.map(i64::from),
                found.git.last_commit.as_ref().map(|commit| &commit.subject),
                found.git.last_commit.as_ref().map(|commit| commit.time),
            ],
        )?;
        Ok(self.connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM projects WHERE id = ?1 AND root = ?2)",
            params![id, path.to_string_lossy()],
            |row| row.get(0),
        )?)
    }

    /// Add a canonical folder, or read it again if it is already there.
    pub(super) fn add_project(&mut self, path: &Path) -> Result<String, CatalogError> {
        nameable(path)?;
        let id = self.id_for_folder(&path.to_string_lossy())?;
        let found = self.read_folder(&id, path)?;
        let writing = self.connection.unchecked_transaction()?;
        writing.execute(
            "INSERT INTO projects (id, root, name, stacks_json, evidence_json, git_state,
                 manual_stacks_json, hidden_stacks_json, created_at)
             VALUES (?1, ?2, ?3, '[]', '[]', 'unknown', '[]', '[]', ?4)
             ON CONFLICT(root) DO NOTHING",
            params![id, path.to_string_lossy(), folder_name(path), now_seconds()],
        )?;
        self.keep_found(&id, path, &found)?;
        writing.commit()?;
        Ok(id)
    }

    /// What a folder holds now, with the corrections the user made.
    fn read_folder(&self, id: &str, path: &Path) -> Result<Found, CatalogError> {
        let detection = detect::detect(path).unwrap_or_else(|| detect::Detection {
            stacks: Vec::new(),
            evidence: vec!["manual folder import".to_string()],
        });
        let git = git::inspect(path);
        let git_state = match git.state {
            Inspection::Known => "known",
            Inspection::NotRepository => "not-repository",
            Inspection::Unknown => "unknown",
        };
        // Read last, so a correction made meanwhile is not undone.
        let existing = self
            .connection
            .query_row(
                "SELECT evidence_json, manual_stacks_json, hidden_stacks_json
                 FROM projects WHERE id = ?1",
                [id],
                |row| {
                    Ok([
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                    ])
                },
            )
            .optional()?
            .map(|row| row.map(|json| list(&json)));
        let [old_evidence, manual, hidden] = existing.unwrap_or_default();
        let mut stacks = detection.stacks;
        stacks.retain(|stack| !hidden.contains(stack));
        for stack in &manual {
            push_unique(&mut stacks, stack);
        }
        let mut evidence = detection.evidence;
        if detect::has_git_marker(path) {
            evidence.push(format!(".git ({git_state})"));
        }
        evidence.extend(
            old_evidence
                .into_iter()
                .filter(|item| item.starts_with("user correction:")),
        );
        Ok(Found {
            stacks,
            evidence,
            git_state,
            git,
        })
    }
}

struct Found {
    stacks: Vec<String>,
    evidence: Vec<String>,
    git_state: &'static str,
    git: git::Summary,
}

/// The library keeps folders as text, so one whose name is not text would be
/// recorded as another folder.
fn nameable(path: &Path) -> Result<(), CatalogError> {
    match path.to_str() {
        Some(_) => Ok(()),
        None => Err(invalid(
            "this folder's path is not valid UTF-8 text; rename it first",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_read_does_not_bring_back_a_project_removed_or_moved_meanwhile() {
        let base = std::env::temp_dir().join(unique_id("late-read"));
        for name in ["old", "new"] {
            std::fs::create_dir_all(base.join(name)).unwrap();
        }
        let base = canonical_directory(&base).unwrap();
        let (old, new) = (base.join("old"), base.join("new"));
        let mut catalog = Catalog::open(&base.join("catalog.sqlite")).unwrap();
        let id = catalog.add_folder(&old).unwrap().id;
        assert!(catalog.update_project(&id, &old).unwrap());

        catalog.move_project(&id, &new).unwrap();
        assert!(!catalog.update_project(&id, &old).unwrap());
        catalog.remove_project(&id).unwrap();
        assert!(!catalog.update_project(&id, &new).unwrap());
        let left = catalog.list_projects(None, None, SortOrder::Name).unwrap();
        assert!(left.is_empty(), "{left:?}");
        // Windows keeps an open database from being deleted.
        drop(catalog);
        let _ = std::fs::remove_dir_all(base);
    }
}
