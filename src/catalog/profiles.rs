//! Saved launch profiles, scripts and set-up detection.

use super::*;
use crate::supervise::{diagnose, ServiceDiagnostic};
use crate::Run;

pub(super) fn name_is_taken(
    connection: &Connection,
    project_id: &str,
    name: &str,
    except_id: &str,
) -> Result<bool, CatalogError> {
    Ok(connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM service_profiles
         WHERE project_id = ?1 AND name = ?2 COLLATE NOCASE AND id != ?3)",
        params![project_id, name, except_id],
        |row| row.get(0),
    )?)
}

impl Catalog {
    pub(super) fn contained_directory(
        root: &Path,
        cwd: &str,
        what: &str,
    ) -> Result<PathBuf, CatalogError> {
        let cwd = canonical_directory(Path::new(cwd))?;
        if !cwd.starts_with(root) {
            return Err(invalid_path(format!(
                "{what} working directory must stay inside the project root"
            )));
        }
        Ok(cwd)
    }

    pub fn save_service_profile(
        &mut self,
        project_id: &str,
        profile_id: Option<&str>,
        name: &str,
        services: &[ServiceSpec],
    ) -> Result<ServiceProfile, CatalogError> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 160 {
            return Err(invalid(
                "service profile name must contain 1–160 characters",
            ));
        }
        if services.is_empty() {
            return Err(invalid(
                "a service profile must contain at least one service",
            ));
        }
        let root = canonical_directory(Path::new(&self.project_root(project_id)?))?;
        validate_service_dependencies(services)?;
        let mut services = services.to_vec();
        for service in &mut services {
            validate_service_spec(service)?;
            service.cwd = Self::contained_directory(&root, &service.cwd, "service")?
                .to_string_lossy()
                .into_owned();
        }
        let id = match profile_id {
            Some(profile_id) => self
                .connection
                .query_row(
                    "SELECT id FROM service_profiles WHERE id = ?1 AND project_id = ?2",
                    params![profile_id, project_id],
                    |row| row.get::<_, String>(0),
                )
                .optional()?
                .ok_or_else(|| invalid("profile does not exist for this project"))?,
            None => unique_id(&format!("service-profile:{project_id}:{name}")),
        };
        if name_is_taken(&self.connection, project_id, name, &id)? {
            return Err(invalid("a profile with this name already exists"));
        }
        self.connection.execute(
            "INSERT INTO service_profiles (id, project_id, name, services_json, created_at) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(id) DO UPDATE SET name = excluded.name, services_json = excluded.services_json",
            params![id, project_id, name, to_json(&services)?, now_seconds()],
        )?;
        Ok(ServiceProfile {
            id,
            project_id: project_id.to_string(),
            name: name.to_string(),
            project_root: root.to_string_lossy().into_owned(),
            services,
        })
    }

    pub fn get_service_profile(&self, id: &str) -> Result<Option<ServiceProfile>, CatalogError> {
        let row: Option<(String, String, String, String)> = self
            .connection
            .query_row(
                "SELECT s.project_id, s.name, s.services_json, p.root
                 FROM service_profiles s JOIN projects p ON p.id = s.project_id
                 WHERE s.id = ?1",
                [id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()?;
        row.map(|(project_id, name, json, root)| {
            Ok(ServiceProfile {
                id: id.to_string(),
                project_id,
                name,
                services: stored_services(&json)?,
                // Starting one checks the folder again.
                project_root: canonical_directory(Path::new(&root))
                    .map_or(root.clone(), |found| found.to_string_lossy().into_owned()),
            })
        })
        .transpose()
    }

    pub fn remove_service_profile(&mut self, id: &str) -> Result<bool, CatalogError> {
        Ok(self
            .connection
            .execute("DELETE FROM service_profiles WHERE id = ?1", [id])?
            > 0)
    }

    pub fn list_service_profiles(
        &self,
        project_id: &str,
    ) -> Result<Vec<ServiceProfileSummary>, CatalogError> {
        let mut statement = self.connection.prepare(
            "SELECT id, project_id, name, services_json FROM service_profiles
             WHERE project_id = ?1 ORDER BY name COLLATE NOCASE, id",
        )?;
        let rows = statement
            .query_map([project_id], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        rows.into_iter()
            .map(|(id, project_id, name, json)| {
                Ok(ServiceProfileSummary {
                    id,
                    project_id,
                    name,
                    services: stored_services(&json)?,
                })
            })
            .collect()
    }

    /// What would stop each saved service from starting. Starts nothing.
    pub fn service_diagnostics(
        &self,
        project_id: &str,
        runs: &[Run],
    ) -> Result<Vec<ServiceDiagnostic>, CatalogError> {
        let root = self.launch_root(project_id)?;
        let profiles: Vec<_> = self
            .list_service_profiles(project_id)?
            .into_iter()
            .map(|profile| (profile.id, profile.name, profile.services))
            .collect();
        Ok(diagnose(&root, project_id, &profiles, runs))
    }

    /// What to start for a saved profile.
    pub fn profile_request(&self, profile_id: &str) -> Result<RunRequest, CatalogError> {
        let profile = self
            .get_service_profile(profile_id)?
            .ok_or_else(|| invalid("service profile does not exist"))?;
        Ok(RunRequest {
            project_id: profile.project_id,
            kind: RunKind::Profile,
            name: profile.name,
            profile_id: Some(profile.id),
            project_root: profile.project_root,
            services: profile.services,
        })
    }

    pub(super) fn launch_root(&self, project_id: &str) -> Result<PathBuf, CatalogError> {
        canonical_directory(Path::new(&self.project_root(project_id)?))
    }

    pub fn list_scripts(&self, project_id: &str) -> Result<Vec<Script>, CatalogError> {
        Ok(scripts::list(&self.launch_root(project_id)?))
    }

    /// The ways this project appears to be run. Reads files; runs nothing.
    pub fn detect_setups(&self, project_id: &str) -> Result<Vec<Setup>, CatalogError> {
        Ok(setup::detect_setups(&self.launch_root(project_id)?))
    }

    /// Write the saved profiles into the project as `kazorbit.json`. `false`
    /// means the file is there already and was left alone.
    pub fn export_setup_file(&self, project_id: &str, replace: bool) -> Result<bool, CatalogError> {
        setup_file::write_setup_file(
            &self.launch_root(project_id)?,
            &self.list_service_profiles(project_id)?,
            replace,
        )
    }

    /// What to start for one of the project's scripts. The command is read
    /// again from the manifests; the caller only supplies the script id.
    pub fn script_request(
        &self,
        project_id: &str,
        script_id: &str,
    ) -> Result<RunRequest, CatalogError> {
        let root = self.launch_root(project_id)?;
        let script = scripts::list(&root)
            .into_iter()
            .find(|script| script.id == script_id)
            .ok_or_else(|| invalid("this script is no longer declared by the project"))?;
        Ok(RunRequest {
            project_id: project_id.to_string(),
            kind: RunKind::Script,
            name: script.name.clone(),
            profile_id: None,
            project_root: root.to_string_lossy().into_owned(),
            services: vec![ServiceSpec {
                id: script.name,
                executable: script.executable,
                args: script.args,
                cwd: script.cwd,
                env_refs: script.env_refs,
                ..ServiceSpec::default()
            }],
        })
    }
}
