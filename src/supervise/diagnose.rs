//! What would stop a saved service from starting, found without starting it.

use super::*;
use crate::redact::redact_line;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ServiceDiagnostic {
    /// The launch profile's name.
    pub profile: String,
    /// The service's id.
    pub service: String,
    /// `bad`, `warn` or `good`.
    pub level: String,
    pub detail: String,
}

/// What a check needs to know about the project as it is now.
struct Now<'a> {
    root: &'a Path,
    project_id: &'a str,
    runs: &'a [Run],
    listening: HashMap<u16, Option<u32>>,
}

impl Now<'_> {
    /// This project's running service that declares `port`, and its profile.
    fn own(&self, port: u16) -> Option<(Option<&str>, &str)> {
        self.runs
            .iter()
            .filter(|run| run.project_id == self.project_id)
            .find_map(|run| {
                let service = run
                    .services
                    .iter()
                    .find(|service| service.state.is_active() && service.port == Some(port))?;
                Some((run.profile_id.as_deref(), service.id.as_str()))
            })
    }

    fn port(
        &self,
        profile_id: &str,
        spec: &ServiceSpec,
        port: u16,
    ) -> Option<(&'static str, String)> {
        if let Some((profile, service)) = self.own(port) {
            return Some(if profile == Some(profile_id) && service == spec.id {
                (
                    "good",
                    format!("Running now: this service holds port {port}"),
                )
            } else {
                (
                    "warn",
                    format!("Port {port} is held by this project's running '{service}' service"),
                )
            });
        }
        let pid = *self.listening.get(&port)?;
        let details = pid.map(platform::details).unwrap_or_default();
        let ours = details
            .cwd
            .as_deref()
            .is_some_and(|cwd| Path::new(cwd).starts_with(self.root));
        Some(if ours {
            (
                "warn",
                format!("Port {port} is in use by something started from this project's folder"),
            )
        } else if spec.background {
            // A tool such as DDEV may already have it up.
            (
                "warn",
                format!("Port {port} is already in use; it may be this service, started elsewhere"),
            )
        } else if details.name.is_empty() {
            ("bad", format!("Port {port} is already taken"))
        } else {
            (
                "bad",
                format!(
                    "Port {port} is already taken by {}",
                    redact_line(&details.name)
                ),
            )
        })
    }

    fn check(&self, profile_id: &str, spec: &ServiceSpec) -> Vec<(&'static str, String)> {
        let mut found = Vec::new();
        let cwd = canonical_directory(Path::new(&spec.cwd)).ok();
        match &cwd {
            None => found.push(("bad", "Its working folder does not exist".to_string())),
            Some(cwd) if !cwd.starts_with(self.root) => {
                found.push(("bad", "Its working folder is outside the project".into()));
            }
            Some(_) => {}
        }
        let cwd = cwd.filter(|cwd| cwd.starts_with(self.root));
        let stop = spec.stop.as_ref().map(|stop| &stop.executable);
        for (what, executable) in
            std::iter::once(("Program", &spec.executable)).chain(stop.map(|s| ("Stop program", s)))
        {
            // A path relative to a folder that is not there cannot be looked up.
            let relative = executable.contains(std::path::is_separator)
                && !Path::new(executable).is_absolute();
            if relative && cwd.is_none() {
                continue;
            }
            let from = cwd.as_deref().unwrap_or(self.root);
            if resolve_executable(executable, from, self.root).is_err() {
                let name = redact_line(executable);
                found.push(("bad", format!("{what} '{name}' was not found")));
            }
        }
        for reference in &spec.env_refs {
            if std::env::var_os(reference).is_none() {
                found.push((
                    "bad",
                    format!("Variable {reference} is not set where Kazorbit runs"),
                ));
            }
        }
        if spec.background && spec.stop.is_none() {
            found.push((
                "bad",
                "It finishes on its own and has no stop command".into(),
            ));
        } else if let Err(error) = validate_service_spec(spec) {
            found.push(("bad", redact_line(&error.to_string())));
        }
        let port = spec.port.and_then(|port| self.port(profile_id, spec, port));
        found.extend(port);
        if found.is_empty() {
            found.push(("good", "Ready to start".to_string()));
        }
        found
    }
}

/// Every service of every saved profile, worst first within each.
pub(crate) fn diagnose(
    root: &Path,
    project_id: &str,
    profiles: &[(String, String, Vec<ServiceSpec>)],
    runs: &[Run],
) -> Vec<ServiceDiagnostic> {
    if profiles.is_empty() {
        return Vec::new();
    }
    let now = Now {
        root,
        project_id,
        runs,
        listening: platform::listeners()
            .into_iter()
            .map(|listener| (listener.port, listener.pid))
            .collect(),
    };
    let mut report = Vec::new();
    for (profile_id, profile, services) in profiles {
        for spec in services {
            let mut found = now.check(profile_id, spec);
            found.sort_by_key(|(level, _)| match *level {
                "bad" => 0,
                "warn" => 1,
                _ => 2,
            });
            report.extend(found.into_iter().map(|(level, detail)| ServiceDiagnostic {
                profile: profile.clone(),
                service: spec.id.clone(),
                level: level.to_string(),
                detail,
            }));
        }
    }
    report
}
