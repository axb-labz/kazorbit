//! This computer: which developer tools it has, and what is listening on its ports.

use crate::redact::redact_line;
use crate::{env, platform};
use crate::{invalid, CatalogError};
use serde::Serialize;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Tool {
    pub name: &'static str,
    pub version: Option<String>,
    /// `ok`, `off` (installed but not answering) or `missing`.
    pub state: &'static str,
}

#[derive(Debug, Clone, Serialize)]
pub struct System {
    pub tools: Vec<Tool>,
    pub disk_free: u64,
    pub disk_total: u64,
}

/// The first line of output, or nothing if it fails or takes too long.
fn ask(program: &Path, args: &[&str], home: &Path) -> Option<String> {
    let mut child = Command::new(program);
    child
        .args(args)
        // Away from any project, so no project's version settings apply.
        .current_dir(home)
        .env_clear()
        .envs(env::service_environment())
        // Corepack would download the tool to say which version it is.
        .env("COREPACK_ENABLE_NETWORK", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = platform::spawn(&mut child, true).ok()?;
    let mut stdout = child.stdout.take()?;
    let (first, received) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut text = Vec::new();
        let mut chunk = [0u8; 4096];
        // The first line is all that is wanted, so it is passed on as soon as it
        // is there: something left running may hold the pipe open for good.
        while let Ok(count @ 1..) = stdout.read(&mut chunk) {
            let had_line = text.contains(&b'\n');
            let room = 4096usize.saturating_sub(text.len());
            text.extend_from_slice(&chunk[..count.min(room)]);
            if !had_line && text.contains(&b'\n') {
                let _ = first.send(text.clone());
            }
        }
        let _ = first.send(text);
    });
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if started.elapsed() < Duration::from_secs(5) => {
                std::thread::sleep(Duration::from_millis(10));
            }
            _ => break None,
        }
    };
    // Nothing may be left holding the pipe.
    platform::signal_group(child.id(), &[], true);
    let _ = child.wait();
    status?.success().then(|| {
        let text = received
            .recv_timeout(Duration::from_millis(500))
            .unwrap_or_default();
        let text = String::from_utf8_lossy(&text);
        text.lines().next().unwrap_or_default().trim().to_string()
    })
}

/// "v20.2.0", "git version 2.47.1" and "PHP 8.4.1 (cli)" all give the number.
fn version(line: &str) -> Option<String> {
    line.split_whitespace()
        .map(|word| word.trim_start_matches('v').trim_end_matches([',', ';']))
        .find(|word| word.starts_with(|c: char| c.is_ascii_digit()) && word.contains('.'))
        .map(str::to_string)
}

const TOOLS: &[(&str, &str, &[&str])] = &[
    ("Git", "git", &["--version"]),
    ("Node.js", "node", &["--version"]),
    ("npm", "npm", &["--version"]),
    ("pnpm", "pnpm", &["--version"]),
    ("Bun", "bun", &["--version"]),
    ("PHP", "php", &["--version"]),
    ("Composer", "composer", &["--version", "--no-ansi"]),
    ("Rust", "cargo", &["--version"]),
    (
        "Python",
        if cfg!(windows) { "python" } else { "python3" },
        &["--version"],
    ),
    ("Docker", "docker", &["--version"]),
];

/// Versions of the usual tools, and whether the Docker daemon answers.
pub fn system_report() -> System {
    let home = platform::home_dir().unwrap_or_else(|| PathBuf::from("/"));
    let tools = std::thread::scope(|scope| {
        let asked: Vec<_> = TOOLS
            .iter()
            .map(|(name, program, args)| {
                let home = &home;
                scope.spawn(move || {
                    let found = env::find_on_path(program);
                    let answer = found.as_ref().and_then(|path| ask(path, args, home));
                    let mut state = if found.is_none() {
                        "missing"
                    } else if answer.is_some() {
                        "ok"
                    } else {
                        "off"
                    };
                    if state == "ok" && *program == "docker" {
                        let daemon = found.as_ref().and_then(|path| {
                            ask(path, &["info", "--format", "{{.ServerVersion}}"], home)
                        });
                        if daemon.is_none() {
                            state = "off";
                        }
                    }
                    Tool {
                        name,
                        version: answer.as_deref().and_then(version),
                        state,
                    }
                })
            })
            .collect();
        asked.into_iter().filter_map(|a| a.join().ok()).collect()
    });
    let (disk_free, disk_total) = platform::disk(&home);
    System {
        tools,
        disk_free,
        disk_total,
    }
}

// --- Ports ------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ListeningPort {
    pub port: u16,
    /// Reachable from other machines, not only this one.
    pub exposed: bool,
    /// Unknown when the process belongs to someone else.
    pub pid: Option<u32>,
    pub group: Option<u32>,
    pub process: String,
    pub command: String,
    pub cwd: Option<String>,
    /// Kazorbit itself, which cannot be stopped from here.
    pub own: bool,
}

pub fn listening_ports() -> Vec<ListeningPort> {
    platform::listeners()
        .into_iter()
        .map(|listener| {
            let details = listener.pid.map(platform::details).unwrap_or_default();
            let command: String = redact_line(&details.command)
                .trim()
                .chars()
                .take(240)
                .collect();
            ListeningPort {
                port: listener.port,
                exposed: listener.exposed,
                pid: listener.pid,
                group: details.group,
                process: redact_line(&details.name),
                command,
                cwd: details.cwd,
                own: listener.pid == Some(std::process::id()),
            }
        })
        .collect()
}

/// Ask the process holding `port` to end, if it is still the one that was shown.
pub fn stop_port(port: u16, pid: u32) -> Result<(), CatalogError> {
    let current = listening_ports()
        .into_iter()
        .find(|p| p.port == port)
        .ok_or_else(|| invalid(format!("nothing is listening on port {port} any more")))?;
    if current.pid != Some(pid) {
        return Err(invalid(format!(
            "port {port} changed hands; check the list again"
        )));
    }
    if current.own || pid <= 1 {
        return Err(invalid("that process cannot be stopped from here"));
    }
    platform::stop_pid(pid)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn our_own_listener_is_found_and_cannot_be_stopped() {
        let socket = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = socket.local_addr().unwrap().port();
        let ports = listening_ports();
        let mine = ports.iter().find(|p| p.port == port).unwrap();
        assert!(mine.own && !mine.exposed, "{mine:?}");
        assert!(stop_port(port, std::process::id()).is_err());
        assert!(stop_port(port, 999_999).is_err());
    }

    #[test]
    fn versions_are_picked_out_of_the_usual_lines() {
        for (line, expected) in [
            ("v20.2.0", "20.2.0"),
            ("git version 2.47.1", "2.47.1"),
            ("PHP 8.4.1 (cli) (built: x)", "8.4.1"),
            ("Docker version 27.3.1, build ce12230", "27.3.1"),
        ] {
            assert_eq!(version(line).as_deref(), Some(expected), "{line}");
        }
    }
}
