//! Asking installed tools for their versions, without letting the project take part.

use super::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ToolProbe {
    Available(Option<String>),
    Missing,
    Failed,
    TimedOut,
}

/// How long an answer is used again, so that reading a whole library does not
/// ask the same tool once for every project.
const REMEMBERED: Duration = Duration::from_secs(30);

pub(super) fn tool_probe(tool: &str) -> ToolProbe {
    static ANSWERS: Mutex<BTreeMap<PathBuf, (Instant, ToolProbe)>> = Mutex::new(BTreeMap::new());
    let answers = || ANSWERS.lock().unwrap_or_else(|poison| poison.into_inner());
    let Some(executable) = env::find_on_path(tool) else {
        return ToolProbe::Missing;
    };
    if let Some((at, probe)) = answers().get(&executable) {
        if at.elapsed() < REMEMBERED {
            return probe.clone();
        }
    }
    let probe = probe_executable(&executable, tool);
    if matches!(probe, ToolProbe::Available(_)) {
        answers().insert(executable, (Instant::now(), probe.clone()));
    }
    probe
}

/// Whether a tool is there, asking its version only when that is wanted.
pub(super) fn find_tool(tool: &str, mode: ProbeMode) -> ToolProbe {
    if mode == ProbeMode::Runtime {
        return tool_probe(tool);
    }
    match env::find_on_path(tool) {
        Some(_) => ToolProbe::Available(None),
        None => ToolProbe::Missing,
    }
}

pub(super) fn probe_executable(executable: &PathBuf, tool: &str) -> ToolProbe {
    let mut command = Command::new(executable);
    command
        .arg(if tool == "go" { "version" } else { "--version" })
        // Version managers read configuration from the working directory, so
        // never probe from inside a scanned repository.
        .current_dir("/")
        .env_clear()
        .envs(env::service_environment())
        // Corepack would download the tool to say which version it is.
        .env("COREPACK_ENABLE_NETWORK", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    // In its own group, so whatever it starts can be stopped with it.
    let mut child = match platform::spawn(&mut command, true) {
        Ok(child) => child,
        Err(_) => return ToolProbe::Failed,
    };
    let stdout = child.stdout.take();
    let (send, received) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut output = Vec::new();
        if let Some(stdout) = stdout {
            let _ = stdout.take(4096).read_to_end(&mut output);
        }
        let _ = send.send(output);
    });
    let group = child.id();
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if started.elapsed() < DOCTOR_COMMAND_TIMEOUT => {
                std::thread::sleep(Duration::from_millis(5))
            }
            _ => break None,
        }
    };
    platform::signal_group(group, &[], true);
    let Some(status) = status else {
        let _ = child.kill();
        let _ = child.wait();
        return ToolProbe::TimedOut;
    };
    if !status.success() {
        return ToolProbe::Failed;
    }
    // Something that left the group may hold the pipe open for good.
    let output = received
        .recv_timeout(Duration::from_millis(500))
        .unwrap_or_default();
    ToolProbe::Available(version_in(&String::from_utf8_lossy(&output)))
}

/// The first dotted number in a `--version` banner.
pub(super) fn version_in(text: &str) -> Option<String> {
    text.split_whitespace().take(8).find_map(|token| {
        let token = token
            .trim_start_matches("go")
            .trim_start_matches('v')
            .trim_end_matches([',', ';', ')']);
        let version = token.starts_with(|c: char| c.is_ascii_digit())
            && token.contains('.')
            && token
                .chars()
                .all(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | '_'));
        version.then(|| format!("version {token}"))
    })
}

pub(super) fn probe_evidence(probe: &ToolProbe) -> String {
    match probe {
        ToolProbe::Available(Some(version)) => format!("available ({version})"),
        ToolProbe::Available(None) => "available (version not reported)".into(),
        ToolProbe::Missing => "missing (executable not found)".into(),
        ToolProbe::Failed => "probe failed".into(),
        ToolProbe::TimedOut => "probe timed out".into(),
    }
}
