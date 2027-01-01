//! Small helpers that assemble a suggested service.

use super::*;

pub(super) fn has(root: &Path, name: &str) -> bool {
    is_regular_file(&root.join(name))
}

pub(super) fn text(root: &Path, name: &str) -> Option<String> {
    safe_manifest_text(&root.join(name))
}

pub(super) fn command(executable: &str, args: &[&str]) -> CommandSpec {
    CommandSpec {
        executable: executable.to_string(),
        args: args.iter().map(|arg| arg.to_string()).collect(),
    }
}

/// A process that keeps running, checked on `port` when it has one.
pub(super) fn process(
    id: &str,
    cwd: &Path,
    executable: &str,
    args: &[&str],
    port: Option<u16>,
) -> ServiceSpec {
    let run = command(executable, args);
    ServiceSpec {
        id: id.to_string(),
        executable: run.executable,
        args: run.args,
        cwd: cwd.to_string_lossy().into_owned(),
        readiness: port.map(|port| ReadinessCheck {
            host: "localhost".to_string(),
            port,
            timeout_ms: 60_000,
        }),
        port,
        ..ServiceSpec::default()
    }
}

/// A tool that starts things and returns, and is told to stop them.
pub(super) fn background(
    id: &str,
    cwd: &Path,
    executable: &str,
    start: &[&str],
    stop: &[&str],
    url: Option<String>,
) -> ServiceSpec {
    ServiceSpec {
        stop: Some(command(executable, stop)),
        background: true,
        url,
        ..process(id, cwd, executable, start, None)
    }
}

pub(super) fn after(mut service: ServiceSpec, other: &str) -> ServiceSpec {
    service.depends_on.push(other.to_string());
    service
}

/// The value of a top-level `key: value` line.
pub(super) fn yaml_value(text: &str, key: &str) -> Option<String> {
    let rest = text
        .lines()
        .find_map(|line| line.strip_prefix(key)?.strip_prefix(':'))?;
    let value = rest.split(" #").next().unwrap_or_default().trim();
    let value = value.trim_matches(|c| c == '"' || c == '\'');
    (!value.is_empty()).then(|| value.to_string())
}

/// Everything under a top-level key, without comments.
pub(super) fn yaml_block(text: &str, key: &str) -> String {
    let mut lines = text.lines();
    let Some(first) = lines.find_map(|line| line.strip_prefix(key)?.strip_prefix(':')) else {
        return String::new();
    };
    let nested = lines
        .filter(|line| !line.trim_start().starts_with('#'))
        .take_while(|line| line.is_empty() || line.starts_with([' ', '\t', '-']));
    std::iter::once(first)
        .chain(nested)
        .collect::<Vec<_>>()
        .join("\n")
}

/// A host name label made from a project name, or nothing usable.
pub(super) fn host_name(name: &str) -> Option<String> {
    let name = name.to_ascii_lowercase().replace([' ', '_'], "-");
    let usable = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.'));
    usable.then_some(name)
}

pub(super) fn setup(id: &str, title: &str, summary: &str) -> Setup {
    Setup {
        id: id.to_string(),
        title: title.to_string(),
        summary: summary.to_string(),
        found: Vec::new(),
        services: Vec::new(),
        notes: Vec::new(),
        ready: true,
    }
}
