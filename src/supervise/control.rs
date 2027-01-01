//! Stopping and restarting what is running.

use super::*;

impl ServiceManager {
    /// Stop the run of one kind for a project, including one still starting.
    pub fn stop(&self, project_id: &str, kind: RunKind) -> Result<Option<Run>, CatalogError> {
        let key: Key = (project_id.to_string(), kind);
        let (run_id, targets, taken) = {
            let mut registry = self.lock();
            registry.refresh();
            let Some(record) = registry.records.get_mut(&key) else {
                return Ok(None);
            };
            record.cancel.store(true, Ordering::SeqCst);
            record.stopped_by_user = true;
            record.stops += 1;
            let run_id = record.run_id;
            let mut registry = self.wait_for_stops(registry, |registry| {
                registry.records.get(&key).is_some_and(Record::stopping)
            });
            let Some(record) = registry.record(&key, run_id) else {
                return Ok(None);
            };
            let (targets, taken) = record.take_targets(|_| true);
            (run_id, targets, taken)
        };
        terminate(targets);
        let mut registry = self.lock();
        let view = registry.record(&key, run_id).map(|record| {
            record.settle(&taken, "stopped by you");
            record.view(&key, MAX_LOG_LINES)
        });
        self.stopped.notify_all();
        Ok(view)
    }

    /// Stop a run and start it again, unless someone else stops it meanwhile.
    pub fn restart(&self, request: RunRequest) -> Result<Run, CatalogError> {
        let key: Key = (request.project_id.clone(), request.kind);
        let before = self.lock().records.get(&key).map(|record| record.stops);
        self.stop(&request.project_id, request.kind)?;
        // The stop above counts once.
        self.launch_unless_stopped(request, before.map(|stops| stops + 1))
    }

    /// Cancel any start in progress for a project.
    pub fn cancel_start(&self, project_id: &str) -> bool {
        let registry = self.lock();
        let mut canceled = false;
        for (key, record) in &registry.records {
            if key.0 == project_id && record.state() == RunState::Starting {
                record.cancel.store(true, Ordering::SeqCst);
                canceled = true;
            }
        }
        canceled
    }

    pub(super) fn idle_profile_record<'a>(
        registry: &'a mut Registry,
        key: &Key,
        service_id: &str,
    ) -> Result<(&'a mut Record, usize), CatalogError> {
        let record = registry
            .records
            .get_mut(key)
            .ok_or_else(|| invalid("this project has no profile run"))?;
        if record.state() == RunState::Starting {
            return Err(invalid("the profile is still starting; cancel it instead"));
        }
        let index = record
            .slots
            .iter()
            .position(|slot| slot.spec.id == service_id)
            .ok_or_else(|| invalid("unknown service"))?;
        Ok((record, index))
    }

    /// Stop one service of a project's profile run.
    pub fn stop_service(&self, project_id: &str, service_id: &str) -> Result<Run, CatalogError> {
        let key: Key = (project_id.to_string(), RunKind::Profile);
        let (run_id, index, target) = {
            let mut registry = self.lock();
            registry.refresh();
            if let Some(slot) = registry.records.get_mut(&key).and_then(|record| {
                record
                    .slots
                    .iter_mut()
                    .find(|slot| slot.spec.id == service_id)
            }) {
                slot.stops += 1;
            }
            let mut registry = self.wait_for_stops(registry, |registry| {
                registry.records.get(&key).is_some_and(|record| {
                    record
                        .slots
                        .iter()
                        .any(|slot| slot.stopping && slot.spec.id == service_id)
                })
            });
            let (record, index) = Self::idle_profile_record(&mut registry, &key, service_id)?;
            let target = record.slots[index].take_target(&record.project_root, true);
            (record.run_id, index, target)
        };
        let taken = target.is_some();
        terminate(target.into_iter().collect());
        let mut registry = self.lock();
        let view = registry.record(&key, run_id).map(|record| {
            let slot = &mut record.slots[index];
            if taken || (!slot.stopping && slot.state.is_active()) {
                slot.settle("stopped by you");
            }
            record.view(&key, MAX_LOG_LINES)
        });
        self.stopped.notify_all();
        view.ok_or_else(|| invalid("the run was replaced"))
    }

    /// Stop tracking a service its own tool keeps running, without stopping it.
    /// The way out when its stop command cannot succeed.
    pub fn release_service(&self, project_id: &str, service_id: &str) -> Result<Run, CatalogError> {
        let key: Key = (project_id.to_string(), RunKind::Profile);
        let mut registry = self.lock();
        registry.refresh();
        let (record, index) = Self::idle_profile_record(&mut registry, &key, service_id)?;
        let slot = &mut record.slots[index];
        if slot.stopping || !slot.held() {
            return Err(invalid("there is nothing to stop tracking"));
        }
        slot.finish(
            RunState::Stopped,
            ServiceHealth::Stopped,
            Some("left running; Kazorbit no longer tracks it".into()),
        );
        Ok(record.view(&key, MAX_LOG_LINES))
    }

    /// Restart one service of a project's profile run.
    pub fn restart_service(&self, project_id: &str, service_id: &str) -> Result<Run, CatalogError> {
        let key: Key = (project_id.to_string(), RunKind::Profile);
        let stops = {
            let registry = self.lock();
            let record = registry.records.get(&key);
            if record.is_some_and(Record::stopping) {
                return Err(invalid("this is still stopping; try again in a moment"));
            }
            record.map_or((0, 0), |record| {
                let slot = record.slots.iter().find(|slot| slot.spec.id == service_id);
                (record.stops, slot.map_or(0, |slot| slot.stops))
            })
        };
        self.stop_service(project_id, service_id)?;
        let (run_id, spec, root_path, cancel) = {
            let mut registry = self.lock();
            let (record, index) = Self::idle_profile_record(&mut registry, &key, service_id)?;
            (
                record.run_id,
                record.slots[index].spec.clone(),
                record.project_root.clone(),
                Arc::clone(&record.cancel),
            )
        };
        let root = open_verified_directory(&root_path, None)?;
        preflight(&spec, &root)?;
        if let Some(port) = spec.port.filter(|_| !spec.background) {
            if platform::port_listening(port) {
                return Err(port_in_use_error(port));
            }
        }
        {
            let mut registry = self.lock();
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
            let record = registry
                .record(&key, run_id)
                .ok_or_else(|| invalid("the run was replaced"))?;
            // One stop of the service is this restart's own.
            let (run_stops, slot_stops) = stops;
            let stopped_again = record
                .slots
                .iter()
                .any(|slot| slot.spec.id == service_id && slot.stops > slot_stops + 1);
            if record.stops != run_stops || stopped_again {
                return Err(canceled_error());
            }
            cancel.store(false, Ordering::SeqCst);
            record.stopped_by_user = false;
            record.message = None;
            if let Some(slot) = record.slots.iter_mut().find(|s| s.spec.id == service_id) {
                if slot.state.is_active() {
                    return Err(invalid(
                        slot.message
                            .clone()
                            .filter(|_| !slot.stopping)
                            .unwrap_or_else(|| "the service is already being restarted".into()),
                    ));
                }
                let stops = slot.stops;
                *slot = Slot::new(spec.clone());
                slot.stops = stops;
            }
        }
        if let Err(error) = self.start_service(&key, run_id, service_id, &root, &cancel) {
            let target = {
                let mut registry = self.lock();
                registry.record(&key, run_id).and_then(|record| {
                    let index = record.slots.iter().position(|s| s.spec.id == service_id)?;
                    record.slots[index].take_target(&record.project_root, false)
                })
            };
            let taken = target.is_some();
            terminate(target.into_iter().collect());
            if let Some(record) = self.lock().record(&key, run_id) {
                // A stop that took the process meanwhile reports how it ended.
                let slot = record
                    .slots
                    .iter_mut()
                    .find(|slot| slot.spec.id == service_id && (taken || !slot.stopping));
                if let Some(slot) = slot {
                    let canceled = cancel.load(Ordering::SeqCst);
                    if slot.stop_failed() || (canceled && slot.state.is_active()) {
                        slot.settle("");
                    } else if !canceled {
                        slot.finish(
                            RunState::Failed,
                            ServiceHealth::Failed,
                            Some(error.to_string()),
                        );
                    }
                    // One the user stopped has not failed.
                    record.message = (!canceled).then(|| error.to_string());
                }
            }
            self.stopped.notify_all();
            return Err(error);
        }
        self.lock()
            .record(&key, run_id)
            .map(|record| record.view(&key, MAX_LOG_LINES))
            .ok_or_else(|| invalid("the run was replaced"))
    }
}
