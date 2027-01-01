//! Starting programs and ending them, with their stop commands.

use super::*;

pub(super) enum Handle {
    /// Our own child.
    Owned(Child),
    /// The command exited successfully but left processes in its group.
    Detached,
    /// Reattached after a restart; verified before every signal.
    Recovered,
}

pub(super) struct Process {
    pub(super) identity: ProcessIdentity,
    pub(super) handle: Handle,
}

/// What stopping one service takes.
pub(super) struct Target {
    /// Our process group, if the service has one.
    pub(super) process: Option<Signal>,
    pub(super) stop: Option<StopPlan>,
}

pub(super) struct Signal {
    /// Process group id, which is also the leader's pid.
    pub(super) group: u32,
    pub(super) child: Option<Child>,
    pub(super) verify: Option<ProcessIdentity>,
}

impl Signal {
    pub(super) fn group(group: u32) -> Self {
        Self {
            group,
            child: None,
            verify: None,
        }
    }
}

pub(super) struct StopPlan {
    pub(super) command: CommandSpec,
    pub(super) cwd: PathBuf,
    pub(super) root: PathBuf,
    pub(super) env_refs: Vec<String>,
    pub(super) logs: Logs,
    pub(super) error: Arc<Mutex<Option<String>>>,
    pub(super) after_signal: bool,
}

/// Stop services: run their stop commands and end their processes.
pub(super) fn terminate(targets: Vec<Target>) {
    let mut processes = Vec::new();
    let mut before = Vec::new();
    let mut after = Vec::new();
    for target in targets {
        processes.extend(target.process);
        if let Some(plan) = target.stop {
            if plan.after_signal {
                after.push(plan);
            } else {
                before.push(plan);
            }
        }
    }
    // Targets are listed in start order, so stop commands run in reverse.
    before.iter().rev().for_each(run_stop_command);
    end_processes(processes);
    after.iter().rev().for_each(run_stop_command);
}

pub(super) fn run_stop_command(plan: &StopPlan) {
    let shown = format!(
        "$ {} {}",
        plan.command.executable,
        plan.command.args.join(" ")
    );
    push_line(&plan.logs, shown.as_bytes());
    let outcome = (|| -> Result<(), String> {
        let text = |error: CatalogError| error.to_string();
        let root = open_verified_directory(&plan.root, None).map_err(text)?;
        let cwd = open_verified_directory(&plan.cwd, Some(&root.canonical)).map_err(text)?;
        let mut child = spawn_command(
            &plan.command.executable,
            &plan.command.args,
            &cwd,
            &root,
            &plan.env_refs,
            &plan.logs,
            true,
        )
        .map_err(text)?;
        let deadline = Instant::now() + STOP_COMMAND_TIMEOUT;
        loop {
            match child.try_wait() {
                Ok(Some(status)) if status.success() => return Ok(()),
                Ok(Some(status)) => {
                    return Err(format!(
                        "exited with status {}",
                        status.code().unwrap_or(-1)
                    ))
                }
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(50))
                }
                other => {
                    platform::signal_group(child.id(), &[], true);
                    let _ = child.wait();
                    return Err(match other {
                        Err(error) => error.to_string(),
                        Ok(_) => "did not finish in time".to_string(),
                    });
                }
            }
        }
    })();
    if let Err(reason) = outcome {
        let message =
            format!("the stop command failed ({reason}); it may still be running, see the log");
        push_line(&plan.logs, message.as_bytes());
        if let Ok(mut error) = plan.error.lock() {
            *error = Some(message);
        }
    }
}

/// Ask nicely, then insist, and reap our children.
pub(super) fn end_processes(mut targets: Vec<Signal>) {
    targets.retain(|target| target.verify.as_ref().is_none_or(verify_process_identity));
    let trees: Vec<Vec<u32>> = targets
        .iter()
        .map(|target| platform::process_tree(target.group))
        .collect();
    for (target, tree) in targets.iter().zip(&trees) {
        platform::signal_group(target.group, tree, false);
    }
    let mut deadline = Instant::now() + STOP_GRACE;
    let mut killed = false;
    loop {
        let mut alive = false;
        for (target, tree) in targets.iter_mut().zip(&trees) {
            if let Some(child) = target.child.as_mut() {
                if matches!(child.try_wait(), Ok(Some(_))) {
                    target.child = None;
                }
            }
            alive |= target.child.is_some()
                || platform::group_alive(target.group)
                || tree.iter().any(|pid| platform::is_running(*pid));
        }
        if !alive {
            return;
        }
        if Instant::now() >= deadline {
            if killed {
                return;
            }
            for (target, tree) in targets.iter().zip(&trees) {
                platform::signal_group(target.group, tree, true);
            }
            killed = true;
            deadline = Instant::now() + Duration::from_secs(2);
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// Start a program in its own process group with the service environment,
/// feeding its output to `logs`.
pub(super) fn spawn_command(
    executable: &str,
    args: &[String],
    cwd: &VerifiedDirectory,
    root: &VerifiedDirectory,
    env_refs: &[String],
    logs: &Logs,
    tied: bool,
) -> Result<Child, CatalogError> {
    let program = resolve_executable(executable, &cwd.canonical, &root.canonical)?;
    let mut command = Command::new(&program);
    command
        .args(args)
        .env_clear()
        .envs(env::service_environment())
        .env("PWD", &cwd.canonical)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    platform::enter(&mut command, &cwd.handle, &cwd.canonical);
    let mut secrets = Vec::new();
    for reference in env_refs {
        let value = std::env::var_os(reference)
            .ok_or_else(|| invalid(format!("environment reference '{reference}' is not set")))?;
        if let Some(text) = value.to_str().filter(|text| is_sensitive(reference, text)) {
            secrets.push(text.as_bytes().to_vec());
        }
        command.env(reference, value);
    }
    let mut child = platform::spawn(&mut command, tied)
        .map_err(|error| invalid(format!("could not launch '{executable}': {error}")))?;
    let secrets = Arc::new(secrets);
    if let Some(stdout) = child.stdout.take() {
        spawn_log_reader(stdout, Arc::clone(logs), Arc::clone(&secrets));
    }
    if let Some(stderr) = child.stderr.take() {
        spawn_log_reader(stderr, Arc::clone(logs), secrets);
    }
    Ok(child)
}

pub(super) fn spawn_into(slot: &mut Slot, root: &VerifiedDirectory) -> Result<(), CatalogError> {
    let spec = &slot.spec;
    let cwd = open_verified_directory(Path::new(&spec.cwd), Some(&root.canonical))?;
    let child = spawn_command(
        &spec.executable,
        &spec.args,
        &cwd,
        root,
        &spec.env_refs,
        &slot.logs,
        !spec.background,
    )?;
    let pid = child.id();
    // A command that has already finished has no readable executable.
    let identity = identify_process(pid).unwrap_or_else(|| ProcessIdentity {
        pid,
        executable: spec.executable.clone(),
        start_token: platform::start_token(pid).unwrap_or_default(),
    });
    slot.process = Some(Process {
        identity,
        handle: Handle::Owned(child),
    });
    Ok(())
}
