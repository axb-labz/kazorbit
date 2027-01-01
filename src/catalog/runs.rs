//! What is running, as recorded for a restart and for read-only readers.

use super::*;

/// A persisted run not refreshed within this time is no longer trusted.
pub(super) const SNAPSHOT_STALE_SECONDS: i64 = 15;

pub(super) fn kind_name(kind: RunKind) -> &'static str {
    match kind {
        RunKind::Profile => "profile",
        RunKind::Script => "script",
    }
}

pub(super) fn list(json: &str) -> Vec<String> {
    serde_json::from_str(json).unwrap_or_default()
}

impl Catalog {
    /// Persist the supervisor's view so it survives a crash and can be read by
    /// integrations in another process.
    pub fn save_run_snapshots(&mut self, snapshots: &[RunSnapshot]) -> Result<(), CatalogError> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        for snapshot in snapshots {
            let kind = kind_name(snapshot.run.kind);
            transaction.execute(
                "INSERT OR REPLACE INTO run_snapshots (project_id, kind, snapshot_json, updated_at)
                 SELECT ?1, ?2, ?3, ?4 WHERE EXISTS(SELECT 1 FROM projects WHERE id = ?1)",
                params![
                    snapshot.run.project_id,
                    kind,
                    to_json(snapshot)?,
                    now_seconds()
                ],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    pub fn load_run_snapshots(&self) -> Result<Vec<(RunSnapshot, i64)>, CatalogError> {
        let mut statement = self
            .connection
            .prepare("SELECT snapshot_json, updated_at FROM run_snapshots")?;
        let rows = statement
            .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get(1)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows
            .into_iter()
            .filter_map(|(json, updated)| Some((serde_json::from_str(&json).ok()?, updated)))
            .collect())
    }

    /// The last status the app reported for a project's services. This reads
    /// only the catalog: no process, port or command is inspected.
    pub fn service_status_snapshot_for_project(
        &self,
        project_id: &str,
    ) -> Result<SupervisionStatus, CatalogError> {
        self.service_status_snapshot_without(project_id, |_| false)
    }

    /// The same, leaving out every service that `hidden` picks.
    pub(crate) fn service_status_snapshot_without(
        &self,
        project_id: &str,
        hidden: impl Fn(&ServiceSpec) -> bool,
    ) -> Result<SupervisionStatus, CatalogError> {
        let snapshots: Vec<(RunSnapshot, i64)> = self
            .load_run_snapshots()?
            .into_iter()
            .filter(|(snapshot, _)| snapshot.run.project_id == project_id)
            .collect();
        if snapshots.is_empty() {
            let services = self
                .list_service_profiles(project_id)?
                .into_iter()
                .flat_map(|profile| profile.services)
                .filter(|service| !hidden(service))
                .map(|service| ManagedServiceStatus {
                    id: service.id,
                    state: "unknown".into(),
                    health: "not-checked".into(),
                    pid: None,
                    message: Some("runtime process status was not checked".into()),
                    logs: Vec::new(),
                })
                .collect();
            return Ok(SupervisionStatus {
                state: "unknown".into(),
                profile_id: None,
                services,
                message: Some("Kazorbit has not run anything for this project".into()),
            });
        }
        let now = now_seconds();
        let mut services = Vec::new();
        let mut states = Vec::new();
        let mut profile_id = None;
        let mut stale = false;
        for (snapshot, updated) in snapshots {
            let outdated = snapshot.run.state.is_active() && now - updated > SNAPSHOT_STALE_SECONDS;
            stale |= outdated;
            states.push(if outdated {
                "unknown"
            } else {
                snapshot.run.state.as_str()
            });
            profile_id = profile_id.or(snapshot.run.profile_id);
            let specs = &snapshot.specs;
            let shown = |id: &str| !specs.iter().any(|spec| spec.id == id && hidden(spec));
            for service in snapshot.run.services {
                if !shown(&service.id) {
                    continue;
                }
                services.push(ManagedServiceStatus {
                    id: service.id,
                    state: if outdated {
                        "unknown".into()
                    } else {
                        service.state.as_str().into()
                    },
                    health: if outdated {
                        "not-checked".into()
                    } else {
                        service.health.as_str().into()
                    },
                    pid: service.pid.filter(|_| !outdated),
                    message: service.message,
                    logs: service.logs,
                });
            }
        }
        let state = [
            "starting", "failed", "running", "unknown", "exited", "stopped",
        ]
        .into_iter()
        .find(|state| states.contains(state))
        .unwrap_or("unknown");
        Ok(SupervisionStatus {
            state: state.into(),
            profile_id,
            services,
            message: Some(
                if stale {
                    "the Kazorbit app has stopped reporting; status is not current"
                } else {
                    "last status reported by the Kazorbit app"
                }
                .into(),
            ),
        })
    }
}
