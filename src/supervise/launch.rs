//! Starting a run, in the order its services need.

use super::*;

impl ServiceManager {
    /// Start a profile or script. Returns once every service has been started
    /// (and is ready, where a readiness check is declared). A failed start
    /// stops what was started and stays listed, with its logs.
    pub fn launch(&self, request: RunRequest) -> Result<Run, CatalogError> {
        self.launch_unless_stopped(request, None)
    }

    /// `stops` is how many stops the previous run had seen. One more since then
    /// means this start is no longer wanted.
    pub(super) fn launch_unless_stopped(
        &self,
        request: RunRequest,
        stops: Option<u64>,
    ) -> Result<Run, CatalogError> {
        let order = validate_service_dependencies(&request.services)?;
        if request.services.is_empty() {
            return Err(invalid(
                "a service profile must contain at least one service",
            ));
        }
        let root = open_verified_directory(Path::new(&request.project_root), None)?;
        for service in &request.services {
            preflight(service, &root)?;
        }
        let key: Key = (request.project_id.clone(), request.kind);
        let cancel = Arc::new(AtomicBool::new(false));
        let run_id = {
            let mut registry = self.lock();
            registry.refresh();
            if registry.shutting_down {
                return Err(invalid("Kazorbit is closing"));
            }
            if registry
                .cleanup_roots
                .iter()
                .any(|busy| overlaps(busy, &root.canonical))
            {
                return Err(invalid("cleanup is running for this project"));
            }
            let seen = registry.records.get(&key).map(|record| record.stops);
            if stops.is_some() && seen != stops {
                return Err(canceled_error());
            }
            if registry.records.get(&key).is_some_and(Record::stopping) {
                return Err(invalid("this is still stopping; try again in a moment"));
            }
            if registry.records.get(&key).is_some_and(Record::is_active) {
                return Err(invalid(match request.kind {
                    RunKind::Profile => "this project's profile is already running",
                    RunKind::Script => "a script is already running for this project",
                }));
            }
            if let Some(port) = request
                .services
                .iter()
                .filter(|service| !service.background)
                .filter_map(|service| service.port)
                .find(|port| platform::port_listening(*port))
            {
                return Err(port_in_use_error(port));
            }
            registry.next_run += 1;
            let run_id = registry.next_run;
            registry.records.insert(
                key.clone(),
                Record {
                    run_id,
                    name: request.name.clone(),
                    profile_id: request.profile_id.clone(),
                    project_root: root.canonical.clone(),
                    slots: request.services.iter().cloned().map(Slot::new).collect(),
                    cancel: Arc::clone(&cancel),
                    message: None,
                    stopped_by_user: false,
                    stops: 0,
                },
            );
            run_id
        };
        for id in order {
            if let Err(error) = self.start_service(&key, run_id, &id, &root, &cancel) {
                let canceled = cancel.load(Ordering::SeqCst);
                let error = if canceled { canceled_error() } else { error };
                self.abort(&key, run_id, (!canceled).then_some(id.as_str()), &error);
                return Err(error);
            }
        }
        let mut registry = self.lock();
        registry.refresh();
        registry
            .record(&key, run_id)
            .map(|record| record.view(&key, MAX_LOG_LINES))
            .ok_or_else(canceled_error)
    }

    pub(super) fn start_service(
        &self,
        key: &Key,
        run_id: u64,
        id: &str,
        root: &VerifiedDirectory,
        cancel: &AtomicBool,
    ) -> Result<(), CatalogError> {
        let spec = {
            let mut registry = self.lock();
            let record = registry.record(key, run_id).ok_or_else(canceled_error)?;
            // Checked under the same lock a stop takes, so no child can be
            // spawned after the run was told to stop.
            if cancel.load(Ordering::SeqCst) {
                return Err(canceled_error());
            }
            let slot = record
                .slots
                .iter_mut()
                .find(|slot| slot.spec.id == id)
                .ok_or_else(|| invalid("unknown service"))?;
            spawn_into(slot, root)?;
            slot.spec.clone()
        };
        if spec.background {
            self.wait_until_started(key, run_id, &spec, cancel)?;
        } else if let Some(check) = &spec.readiness {
            self.wait_until_ready(key, run_id, &spec, check, cancel)?;
        }
        let mut registry = self.lock();
        let record = registry.record(key, run_id).ok_or_else(canceled_error)?;
        if let Some(slot) = record.slots.iter_mut().find(|slot| slot.spec.id == id) {
            if slot.state == RunState::Starting {
                slot.state = RunState::Running;
                slot.health = if spec.readiness.is_some() {
                    ServiceHealth::Ready
                } else {
                    ServiceHealth::Unchecked
                };
            }
        }
        Ok(())
    }

    /// Wait for a start command that finishes on its own.
    pub(super) fn wait_until_started(
        &self,
        key: &Key,
        run_id: u64,
        spec: &ServiceSpec,
        cancel: &AtomicBool,
    ) -> Result<(), CatalogError> {
        let deadline = Instant::now() + BACKGROUND_START_TIMEOUT;
        while Instant::now() < deadline {
            if cancel.load(Ordering::SeqCst) {
                return Err(canceled_error());
            }
            {
                let mut registry = self.lock();
                let record = registry.record(key, run_id).ok_or_else(canceled_error)?;
                let slot = record
                    .slots
                    .iter_mut()
                    .find(|slot| slot.spec.id == spec.id)
                    .ok_or_else(canceled_error)?;
                slot.refresh();
                if slot.held() {
                    return Ok(());
                }
                if slot.process.is_none() {
                    return Err(invalid(format!(
                        "service '{}' did not start: {}",
                        spec.id,
                        slot.message.clone().unwrap_or_default()
                    )));
                }
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        Err(invalid(format!(
            "service '{}' did not finish starting within {} minutes",
            spec.id,
            BACKGROUND_START_TIMEOUT.as_secs() / 60
        )))
    }

    pub(super) fn wait_until_ready(
        &self,
        key: &Key,
        run_id: u64,
        spec: &ServiceSpec,
        check: &ReadinessCheck,
        cancel: &AtomicBool,
    ) -> Result<(), CatalogError> {
        // Published container ports are owned by the Docker daemon.
        let daemon = Path::new(&spec.executable)
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| {
                matches!(
                    name,
                    "docker" | "docker-compose" | "podman" | "podman-compose" | "sail"
                )
            });
        let timeout = Duration::from_millis(check.timeout_ms.min(MAX_READINESS_TIMEOUT_MS));
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if cancel.load(Ordering::SeqCst) {
                return Err(canceled_error());
            }
            let pid = {
                let mut registry = self.lock();
                let record = registry.record(key, run_id).ok_or_else(canceled_error)?;
                let slot = record
                    .slots
                    .iter_mut()
                    .find(|slot| slot.spec.id == spec.id)
                    .ok_or_else(canceled_error)?;
                slot.refresh();
                match &slot.process {
                    Some(process) => process.identity.pid,
                    None => {
                        return Err(invalid(format!(
                            "service '{}' exited before it was ready: {}",
                            spec.id,
                            slot.message.clone().unwrap_or_default()
                        )));
                    }
                }
            };
            if port_ready(pid, check, daemon) {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        Err(invalid(format!(
            "service '{}' did not become ready on {}:{} within {} seconds",
            spec.id,
            check.host,
            check.port,
            timeout.as_secs()
        )))
    }

    pub(super) fn abort(&self, key: &Key, run_id: u64, failed: Option<&str>, error: &CatalogError) {
        let (targets, taken) = {
            let mut registry = self.lock();
            let closing_and_keeping =
                registry.shutting_down && !self.stop_background_on_exit.load(Ordering::SeqCst);
            let Some(record) = registry.record(key, run_id) else {
                return;
            };
            // A failure elsewhere leaves a container project up, as it may have
            // been running before this start. Canceling stops it.
            let leave_held = failed.is_some() || closing_and_keeping;
            record.take_targets(|slot| !(leave_held && slot.held()))
        };
        terminate(targets);
        let mut registry = self.lock();
        if let Some(record) = registry.record(key, run_id) {
            let left: Vec<&str> = record
                .slots
                .iter()
                .filter(|slot| slot.held() && !slot.stopping)
                .map(|slot| slot.spec.id.as_str())
                .collect();
            record.message = Some(if left.is_empty() {
                error.to_string()
            } else {
                format!("{error}. Left running: {}", left.join(", "))
            });
            // One whose stop failed is settled here, once: settling it again
            // would find no error and call it stopped.
            let mut stuck = None;
            for (index, slot) in record.slots.iter_mut().enumerate() {
                if Some(slot.spec.id.as_str()) == failed
                    && (taken.contains(&index) || !slot.stopping)
                {
                    if slot.stop_failed() {
                        slot.settle("");
                        stuck = Some(index);
                    } else {
                        let message = slot.message.clone().unwrap_or_else(|| error.to_string());
                        slot.finish(RunState::Failed, ServiceHealth::Failed, Some(message));
                    }
                }
            }
            record.stopped_by_user |= failed.is_none();
            let taken: Vec<usize> = taken
                .into_iter()
                .filter(|index| Some(*index) != stuck)
                .collect();
            record.settle(&taken, "not running: the start did not complete");
        }
        self.stopped.notify_all();
    }
}
