//! Running a task's commands and following their output.

use super::*;

impl TaskManager {
    pub(super) fn work(&self, id: u64, kind: TaskKind, steps: Vec<Step>, cancel: &AtomicBool) {
        let mut packages = Vec::new();
        let mut failures = Vec::new();
        for (index, step) in steps.iter().enumerate() {
            if cancel.load(Ordering::SeqCst) {
                break;
            }
            self.change(id, |task| {
                task.step = index;
                task.command = step.command.clone();
            });
            let at = if step.folder.is_empty() {
                String::new()
            } else {
                format!(" in {}", step.folder)
            };
            self.line(id, &format!("$ {}{at}", step.command));
            match self.run(id, kind, step, cancel) {
                Ok(found) => packages.extend(found),
                Err(reason) => failures.push(format!("{}{at}: {reason}", step.program)),
            }
        }
        let stopped = cancel.load(Ordering::SeqCst);
        self.change(id, |task| {
            task.summary = if stopped {
                "Stopped".to_string()
            } else if !failures.is_empty() {
                failures.join(". ")
            } else {
                let found = summary(kind, &packages);
                if task.skipped.is_empty() {
                    found
                } else {
                    format!("{found}. Not checked: {}", task.skipped.join(", "))
                }
            };
            task.packages = packages;
            task.state = if stopped {
                TaskState::Stopped
            } else if failures.is_empty() {
                TaskState::Done
            } else {
                TaskState::Failed
            };
            task.finished_at = Some(now_seconds());
        });
    }

    pub(super) fn run(
        &self,
        id: u64,
        kind: TaskKind,
        step: &Step,
        cancel: &AtomicBool,
    ) -> Result<Vec<Package>, String> {
        let program = env::find_on_path(&step.program)
            .ok_or_else(|| format!("{} is not installed", step.program))?;
        let mut command = Command::new(program);
        command
            .args(&step.args)
            .current_dir(&step.dir)
            .env_clear()
            .envs(env::service_environment())
            // Nothing can answer a question, so nothing should wait for one.
            .env("CI", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("SSH_ASKPASS_REQUIRE", "never")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if cfg!(windows) && matches!(kind, TaskKind::Audit | TaskKind::Outdated) {
            command.env(env::NO_CURRENT_DIRECTORY, "1");
        }
        if step.program == "git" {
            // What the repository's own configuration would run is overridden.
            let guard = Repository::containing(&step.dir)
                .flatten()
                .ok_or_else(|| "this repository could not be read safely".to_string())
                .and_then(|repository| {
                    let push = kind == TaskKind::Push;
                    let mut overrides = repository.network_guard(&step.dir, push)?;
                    if kind == TaskKind::Tidy {
                        overrides.extend(repository.keep_expiry()?);
                    }
                    Ok(overrides)
                });
            // The interface shows a failure by its last line.
            let overrides = guard.inspect_err(|reason| self.line(id, reason))?;
            command
                .env("GIT_CONFIG_COUNT", overrides.len().to_string())
                .env("GIT_ALLOW_PROTOCOL", "file:git:http:https:ssh");
            for (index, (key, value)) in overrides.iter().enumerate() {
                command
                    .env(format!("GIT_CONFIG_KEY_{index}"), key)
                    .env(format!("GIT_CONFIG_VALUE_{index}"), value);
            }
        }
        // A check reads manifests; it must not switch package manager for one.
        if matches!(kind, TaskKind::Audit | TaskKind::Outdated) {
            command
                .env("COREPACK_ENABLE_PROJECT_SPEC", "0")
                .env("npm_config_manage_package_manager_versions", "false");
        }
        // Private dependencies and remotes are often reached over SSH.
        if let Some(agent) = std::env::var_os("SSH_AUTH_SOCK") {
            command.env("SSH_AUTH_SOCK", agent);
        }
        // Installing may follow a change to the manifest, which CI mode forbids.
        if kind == TaskKind::Install {
            command.env("YARN_ENABLE_IMMUTABLE_INSTALLS", "false");
        }
        let mut child = platform::spawn(&mut command, true).map_err(|error| error.to_string())?;
        let reading = matches!(kind, TaskKind::Audit | TaskKind::Outdated);
        let report = Arc::new(Mutex::new(String::new()));
        // A report on stdout is for parsing; its JSON is not worth showing.
        let parsed = reading && step.program != "cargo"
            || step.args.first().is_some_and(|arg| arg == "audit");
        let out = self.follow(id, child.stdout.take(), parsed.then(|| report.clone()));
        let err = self.follow(
            id,
            child.stderr.take(),
            (reading && !parsed).then(|| report.clone()),
        );
        let group = child.id();
        let started = Instant::now();
        let mut asked: Option<Instant> = None;
        let mut late = false;
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => {}
                Err(error) => return Err(error.to_string()),
            }
            late |= asked.is_none() && started.elapsed() > TIMEOUT;
            if cancel.load(Ordering::SeqCst) || late {
                match asked {
                    None => {
                        platform::signal_group(group, &[], false);
                        asked = Some(Instant::now());
                    }
                    Some(at) if at.elapsed() > Duration::from_secs(3) => {
                        platform::signal_group(group, &[], true);
                    }
                    Some(_) => {}
                }
            }
            std::thread::sleep(Duration::from_millis(30));
        };
        // Anything left in the group would hold the pipes open.
        platform::signal_group(group, &[], true);
        // Something that left the group may keep them open for good, so the
        // rest of its output is given a moment and no more.
        let deadline = Instant::now() + DRAIN;
        for reader in [out, err].into_iter().flatten() {
            while !reader.is_finished() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
            if reader.is_finished() {
                let _ = reader.join();
            }
        }
        if late {
            return Err("took too long and was stopped".to_string());
        }
        if !reading {
            return if status.success() {
                Ok(Vec::new())
            } else {
                Err(format!("exited with {}", status.code().unwrap_or(-1)))
            };
        }
        let text = report.lock().map(|r| r.clone()).unwrap_or_default();
        match read_report(&step.program, kind, &text, &step.folder) {
            Some(packages) if believable(&step.program, kind, status.code(), packages.len()) => {
                Ok(packages)
            }
            _ => Err(format!(
                "gave no report (exit {}). See the output",
                status.code().unwrap_or(-1)
            )),
        }
    }

    /// Show a stream line by line, keeping a copy for parsing when asked.
    pub(super) fn follow(
        &self,
        id: u64,
        stream: Option<impl Read + Send + 'static>,
        keep: Option<Arc<Mutex<String>>>,
    ) -> Option<std::thread::JoinHandle<()>> {
        let stream = stream?;
        let manager = self.clone();
        Some(std::thread::spawn(move || {
            let mut reader = BufReader::new(stream);
            let mut bytes = Vec::new();
            // Only the start of a very long line is shown.
            let mut line_starts = true;
            loop {
                bytes.clear();
                match (&mut reader).take(64 * 1024).read_until(b'\n', &mut bytes) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
                let text = String::from_utf8_lossy(&bytes);
                let show = std::mem::replace(&mut line_starts, bytes.ends_with(b"\n"));
                match &keep {
                    Some(keep) => {
                        if let Ok(mut kept) = keep.lock() {
                            if kept.len() + text.len() <= MAX_REPORT {
                                kept.push_str(&text);
                            }
                        }
                        // Progress and warnings are still worth seeing.
                        if show && !text.trim_start().starts_with(['{', '}', '"', '[', ']']) {
                            manager.line(id, text.trim_end());
                        }
                    }
                    None if show => manager.line(id, text.trim_end()),
                    None => {}
                }
            }
        }))
    }
}
