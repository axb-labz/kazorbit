//! Listing runs, carrying them across restarts, and closing.

use super::*;

impl ServiceManager {
    /// Every run, live and finished. Never waits for a starting service.
    pub fn list_runs(&self) -> Vec<Run> {
        let mut registry = self.lock();
        registry.refresh();
        registry
            .records
            .iter()
            .map(|(key, record)| record.view(key, MAX_LOG_LINES))
            .collect()
    }

    /// What of a project is still up, and why if a stop failed.
    pub fn still_running(&self, project_id: &str) -> Option<String> {
        let mut registry = self.lock();
        registry.refresh();
        let left: Vec<String> = registry
            .records
            .iter()
            .filter(|(key, _)| key.0 == project_id)
            .flat_map(|(_, record)| &record.slots)
            .filter(|slot| slot.stopping || slot.state.is_active())
            .map(|slot| match &slot.message {
                Some(message) => format!("{} ({message})", slot.spec.id),
                None => slot.spec.id.clone(),
            })
            .collect();
        (!left.is_empty()).then(|| left.join(", "))
    }

    /// Forget a project's finished runs. Anything still up stays listed, so it
    /// can still be stopped.
    pub fn forget_project(&self, project_id: &str) {
        self.lock()
            .records
            .retain(|key, record| key.0 != project_id || record.is_active());
    }

    pub fn snapshots(&self) -> Vec<RunSnapshot> {
        let owner = identify_process(std::process::id());
        let mut registry = self.lock();
        registry.refresh();
        registry
            .records
            .iter()
            .map(|(key, record)| RunSnapshot {
                run: record.view(key, SNAPSHOT_LOG_LINES),
                project_root: record.project_root.to_string_lossy().into_owned(),
                specs: record.slots.iter().map(|slot| slot.spec.clone()).collect(),
                identities: record
                    .slots
                    .iter()
                    .filter_map(|slot| {
                        let process = slot.process.as_ref()?;
                        // A shebang chain (env -> node) changes the image after
                        // spawn, so record what is running now.
                        let current = identify_process(process.identity.pid)
                            .filter(|now| now.start_token == process.identity.start_token)
                            .unwrap_or_else(|| process.identity.clone());
                        Some((slot.spec.id.clone(), current))
                    })
                    .collect(),
                owner: owner.clone(),
            })
            .collect()
    }

    /// Reattach to the processes of a run left behind by a previous session. A
    /// run that still has a live owner, or no verifiable process, is ignored.
    pub fn recover(&self, snapshot: &RunSnapshot) -> bool {
        if snapshot.owner.as_ref().is_some_and(verify_process_identity) {
            return false;
        }
        let verified: HashMap<&str, &ProcessIdentity> = snapshot
            .identities
            .iter()
            .filter(|(_, identity)| verify_process_identity(identity))
            .map(|(id, identity)| (id.as_str(), identity))
            .collect();
        let held: HashSet<&str> = snapshot
            .specs
            .iter()
            .filter(|spec| spec.background && spec.stop.is_some())
            .map(|spec| spec.id.as_str())
            .filter(|id| {
                snapshot
                    .run
                    .services
                    .iter()
                    .any(|service| service.id == *id && service.state == RunState::Running)
            })
            .collect();
        if verified.is_empty() && held.is_empty() {
            return false;
        }
        let key: Key = (snapshot.run.project_id.clone(), snapshot.run.kind);
        let mut registry = self.lock();
        if registry.records.get(&key).is_some_and(Record::is_active) {
            return false;
        }
        registry.next_run += 1;
        let slots = snapshot
            .specs
            .iter()
            .map(|spec| {
                let mut slot = Slot::new(spec.clone());
                match verified.get(spec.id.as_str()) {
                    Some(identity) => {
                        slot.state = RunState::Running;
                        slot.health = ServiceHealth::Unchecked;
                        slot.process = Some(Process {
                            identity: (*identity).clone(),
                            handle: Handle::Recovered,
                        });
                        push_line(
                            &slot.logs,
                            b"Reattached after a restart; earlier output is not available.",
                        );
                    }
                    None if held.contains(spec.id.as_str()) => {
                        slot.mark_held("started by Kazorbit earlier; not checked since")
                    }
                    None => slot.finish(RunState::Stopped, ServiceHealth::Stopped, None),
                }
                slot
            })
            .collect();
        let record = Record {
            run_id: registry.next_run,
            name: snapshot.run.name.clone(),
            profile_id: snapshot.run.profile_id.clone(),
            project_root: PathBuf::from(&snapshot.project_root),
            slots,
            cancel: Arc::default(),
            message: Some("Recovered after a restart".into()),
            stopped_by_user: false,
            stops: 0,
        };
        registry.records.insert(key, record);
        true
    }

    /// Stop what would not outlive the app and refuse new launches. Called when
    /// the app exits.
    pub fn shutdown(&self) {
        let keep = !self.stop_background_on_exit.load(Ordering::SeqCst);
        let mut targets = Vec::new();
        let mut taken = Vec::new();
        {
            let mut registry = self.lock();
            registry.shutting_down = true;
            registry.refresh();
            for (key, record) in &mut registry.records {
                record.cancel.store(true, Ordering::SeqCst);
                record.stopped_by_user = true;
                let (mine, slots) = record.take_targets(|slot| !(keep && slot.held()));
                targets.extend(mine);
                taken.push((key.clone(), record.run_id, slots));
            }
        }
        terminate(targets);
        let mut registry = self.lock();
        for (key, run_id, slots) in taken {
            if let Some(record) = registry.record(&key, run_id) {
                record.settle(&slots, "stopped because Kazorbit closed");
            }
        }
        self.stopped.notify_all();
        // Stops under way elsewhere must finish before the process exits, or a
        // half-run stop command and unkilled processes would be left behind.
        drop(self.wait_for_stops(registry, |registry| {
            registry.records.values().any(Record::stopping)
        }));
    }

    /// Run `cleanup` knowing whether anything is running in `root`, while new
    /// launches there are refused.
    pub fn with_cleanup_guard<T>(
        &self,
        root: &Path,
        cleanup: impl FnOnce(bool) -> Result<T, CatalogError>,
    ) -> Result<T, CatalogError> {
        struct Release<'a>(&'a ServiceManager, PathBuf);
        impl Drop for Release<'_> {
            fn drop(&mut self) {
                let mut registry = self.0.lock();
                if let Some(index) = registry.cleanup_roots.iter().position(|r| r == &self.1) {
                    registry.cleanup_roots.remove(index);
                }
            }
        }
        let root = canonical_directory(root)?;
        let active = {
            let mut registry = self.lock();
            registry.refresh();
            let active = registry.records.values().any(|record| {
                // Its folder may have been moved, with a link left in its place.
                let now = platform::canonicalize(&record.project_root);
                record.is_active()
                    && (overlaps(&record.project_root, &root)
                        || now.is_ok_and(|now| overlaps(&now, &root)))
            });
            registry.cleanup_roots.push(root.clone());
            active
        };
        let _release = Release(self, root);
        cleanup(active)
    }
}
