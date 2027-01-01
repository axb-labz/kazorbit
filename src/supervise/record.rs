//! The state kept for each service and run.

use super::*;

pub(super) struct Slot {
    pub(super) spec: ServiceSpec,
    pub(super) state: RunState,
    pub(super) health: ServiceHealth,
    pub(super) message: Option<String>,
    pub(super) logs: Logs,
    pub(super) process: Option<Process>,
    /// A stop is in progress outside the lock.
    pub(super) stopping: bool,
    /// Why the last stop command failed.
    pub(super) stop_error: Arc<Mutex<Option<String>>>,
    /// Counts stops of this one service, so a restart can tell one arrived.
    pub(super) stops: u64,
}

impl Slot {
    pub(super) fn new(spec: ServiceSpec) -> Self {
        Self {
            spec,
            state: RunState::Starting,
            health: ServiceHealth::Starting,
            message: None,
            logs: Logs::default(),
            process: None,
            stopping: false,
            stop_error: Arc::default(),
            stops: 0,
        }
    }

    pub(super) fn stop_failed(&self) -> bool {
        self.stop_error.lock().is_ok_and(|error| error.is_some())
    }

    pub(super) fn finish(
        &mut self,
        state: RunState,
        health: ServiceHealth,
        message: Option<String>,
    ) {
        self.state = state;
        self.health = health;
        self.message = message;
        self.process = None;
        self.stopping = false;
    }

    /// Up, with no process of ours: its own tool keeps it running.
    pub(super) fn held(&self) -> bool {
        self.spec.background && self.process.is_none() && self.state == RunState::Running
    }

    pub(super) fn mark_held(&mut self, message: &str) {
        self.process = None;
        self.state = RunState::Running;
        self.health = ServiceHealth::Ready;
        self.message = Some(message.to_string());
    }

    /// End a stop. A background service stays running when its stop command
    /// failed, so it can be tried again.
    pub(super) fn settle(&mut self, message: &str) {
        let error = self
            .stop_error
            .lock()
            .ok()
            .and_then(|mut error| error.take());
        let Some(error) = error else {
            self.finish(
                RunState::Stopped,
                ServiceHealth::Stopped,
                Some(message.to_string()),
            );
            return;
        };
        if self.spec.background {
            // Whatever state it was in, what the command should have taken down
            // may still be up: keep it, to be stopped again or let go.
            self.process = None;
            self.state = RunState::Running;
            self.stopping = false;
            self.message = Some(error);
        } else {
            self.finish(RunState::Stopped, ServiceHealth::Stopped, Some(error));
        }
        self.health = ServiceHealth::StopFailed;
    }

    /// Fold in whatever the operating system says happened since last time.
    pub(super) fn refresh(&mut self) {
        if self.stopping {
            return;
        }
        let Some(process) = self.process.as_mut() else {
            return;
        };
        let group = process.identity.pid;
        match &mut process.handle {
            Handle::Owned(child) => {
                let Ok(Some(status)) = child.try_wait() else {
                    return;
                };
                if status.success() && self.spec.background {
                    self.mark_held("started; its own tool keeps it running");
                    return;
                }
                let survivors = platform::group_alive(group);
                if status.success() && survivors {
                    process.handle = Handle::Detached;
                    self.message = Some("command exited; its processes are still running".into());
                } else if status.success() {
                    self.finish(
                        RunState::Exited,
                        ServiceHealth::Completed,
                        Some("exited with status 0".into()),
                    );
                } else {
                    if survivors {
                        std::thread::spawn(move || end_processes(vec![Signal::group(group)]));
                    }
                    let message = match platform::exit_signal(&status) {
                        Some(signal) => format!("ended by signal {signal}"),
                        None => format!("exited with status {}", status.code().unwrap_or(-1)),
                    };
                    self.finish(RunState::Failed, ServiceHealth::Failed, Some(message));
                }
            }
            Handle::Detached => {
                if !platform::group_alive(group) {
                    self.finish(
                        RunState::Exited,
                        ServiceHealth::Completed,
                        Some("processes ended".into()),
                    );
                }
            }
            Handle::Recovered => {
                if !verify_process_identity(&process.identity) {
                    // A live process under this number with another start time is a
                    // stranger that reused it, and so is its group.
                    let reused = platform::start_token(process.identity.pid)
                        .is_some_and(|token| token != process.identity.start_token);
                    if !reused && platform::group_alive(group) {
                        process.handle = Handle::Detached;
                    } else {
                        self.finish(
                            RunState::Exited,
                            ServiceHealth::Stopped,
                            Some("process ended".into()),
                        );
                    }
                }
            }
        }
    }

    /// What stopping this service takes. `asked` means the user chose this
    /// service, which also covers a container start that failed part way.
    /// Whoever takes a target must `settle` the slot; nobody else may.
    pub(super) fn take_target(&mut self, project_root: &Path, asked: bool) -> Option<Target> {
        if self.stopping {
            return None;
        }
        let stop = self
            .spec
            .stop
            .clone()
            .filter(|_| {
                self.process.is_some()
                    || self.held()
                    || (asked && self.spec.background && self.state == RunState::Failed)
            })
            .map(|command| StopPlan {
                command,
                cwd: PathBuf::from(&self.spec.cwd),
                root: project_root.to_path_buf(),
                env_refs: self.spec.env_refs.clone(),
                logs: Arc::clone(&self.logs),
                error: Arc::clone(&self.stop_error),
                // A start command still in progress is ended first, so that it
                // cannot bring things up again behind the stop command.
                after_signal: self.spec.background,
            });
        let process = self.process.take().map(|process| {
            let group = process.identity.pid;
            match process.handle {
                Handle::Owned(child) => Signal {
                    group,
                    child: Some(child),
                    verify: None,
                },
                Handle::Detached => Signal::group(group),
                Handle::Recovered => Signal {
                    group,
                    child: None,
                    verify: Some(process.identity),
                },
            }
        });
        if process.is_none() && stop.is_none() {
            return None;
        }
        self.stopping = true;
        Some(Target { process, stop })
    }

    pub(super) fn view(&self, log_lines: usize) -> ServiceState {
        ServiceState {
            id: self.spec.id.clone(),
            state: self.state,
            health: if self.stopping {
                ServiceHealth::Stopping
            } else {
                self.health
            },
            pid: self.process.as_ref().map(|process| process.identity.pid),
            port: self.spec.port,
            message: self.message.clone(),
            logs: logs_tail(&self.logs, log_lines),
        }
    }
}

pub(super) struct Record {
    pub(super) run_id: u64,
    pub(super) name: String,
    pub(super) profile_id: Option<String>,
    pub(super) project_root: PathBuf,
    pub(super) slots: Vec<Slot>,
    pub(super) cancel: Arc<AtomicBool>,
    pub(super) message: Option<String>,
    pub(super) stopped_by_user: bool,
    /// Counts whole-run stops, so a restart can tell one arrived meanwhile.
    pub(super) stops: u64,
}

impl Record {
    pub(super) fn is_active(&self) -> bool {
        self.slots
            .iter()
            .any(|slot| slot.state.is_active() || slot.stopping)
    }

    pub(super) fn state(&self) -> RunState {
        let any = |state| self.slots.iter().any(|slot| slot.state == state);
        if any(RunState::Starting) {
            RunState::Starting
        } else if any(RunState::Failed) {
            RunState::Failed
        } else if any(RunState::Running) {
            RunState::Running
        } else if self.stopped_by_user || self.slots.iter().all(|s| s.state == RunState::Stopped) {
            RunState::Stopped
        } else {
            RunState::Exited
        }
    }

    pub(super) fn view(&self, key: &Key, log_lines: usize) -> Run {
        Run {
            project_id: key.0.clone(),
            kind: key.1,
            name: self.name.clone(),
            profile_id: self.profile_id.clone(),
            state: self.state(),
            services: self.slots.iter().map(|slot| slot.view(log_lines)).collect(),
            message: self.message.clone(),
        }
    }

    pub(super) fn stopping(&self) -> bool {
        self.slots.iter().any(|slot| slot.stopping)
    }

    /// Targets for the services `wanted` picks, and which slots they came from.
    pub(super) fn take_targets(
        &mut self,
        wanted: impl Fn(&Slot) -> bool,
    ) -> (Vec<Target>, Vec<usize>) {
        let mut targets = Vec::new();
        let mut taken = Vec::new();
        for (index, slot) in self.slots.iter_mut().enumerate() {
            if !wanted(slot) {
                continue;
            }
            if let Some(target) = slot.take_target(&self.project_root, false) {
                targets.push(target);
                taken.push(index);
            }
        }
        (targets, taken)
    }

    /// After stopping: settle the slots this caller took, and those that never
    /// got a process. A slot another stop is working on is left to it.
    pub(super) fn settle(&mut self, taken: &[usize], message: &str) {
        for (index, slot) in self.slots.iter_mut().enumerate() {
            let unstarted = !slot.stopping && slot.process.is_none() && !slot.held();
            if (taken.contains(&index) || unstarted) && slot.state.is_active() {
                slot.settle(message);
            } else if taken.contains(&index) {
                slot.stopping = false;
            }
        }
    }
}

pub(super) type Key = (String, RunKind);

#[derive(Default)]
pub(super) struct Registry {
    pub(super) records: BTreeMap<Key, Record>,
    pub(super) next_run: u64,
    pub(super) cleanup_roots: Vec<PathBuf>,
    pub(super) shutting_down: bool,
}

impl Registry {
    pub(super) fn refresh(&mut self) {
        for record in self.records.values_mut() {
            record.slots.iter_mut().for_each(Slot::refresh);
        }
    }

    pub(super) fn record(&mut self, key: &Key, run_id: u64) -> Option<&mut Record> {
        self.records
            .get_mut(key)
            .filter(|record| record.run_id == run_id)
    }
}
