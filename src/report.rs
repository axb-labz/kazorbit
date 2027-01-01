//! Text meant to leave Kazorbit: what to tell a coding agent about a failed
//! service, and the document that hands a project to someone else. Secret-like
//! values are hidden and the home folder is written as `~`.

use crate::redact::{redact_line, redact_lines};
use crate::{git, scripts};
use crate::{
    inspect_project_doctor, inspect_release_readiness, validate_service_dependencies, Catalog,
    CatalogError, DoctorCheck, ServiceSpec, ServiceState,
};
use std::fmt::Write;

const LOG_LINES: usize = 40;

/// `YYYY-MM-DD` in UTC for unix seconds.
fn day(seconds: i64) -> String {
    // Howard Hinnant's civil-from-days.
    let z = seconds.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let date = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{date:02}")
}

/// A command as it is typed in `cwd`, where a program inside it is named from there.
fn command_line(executable: &str, args: &[String], cwd: &str) -> String {
    let own = match std::path::Path::new(executable).strip_prefix(cwd) {
        Ok(inside) if !cwd.is_empty() => format!("./{}", inside.display()),
        _ => executable.to_string(),
    };
    let words = std::iter::once(own.as_str()).chain(args.iter().map(String::as_str));
    let line = words
        .map(|word| {
            if word.is_empty() || word.contains(char::is_whitespace) {
                format!("\"{word}\"")
            } else {
                word.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    redact_line(&line)
}

fn folder(root: &str, cwd: &str) -> String {
    match std::path::Path::new(cwd).strip_prefix(root) {
        Ok(rest) if rest.as_os_str().is_empty() => "the project folder".to_string(),
        Ok(rest) => format!("`{}`", rest.display()),
        Err(_) => format!("`{cwd}`"),
    }
}

fn private(text: String) -> String {
    let home = crate::platform::home_dir();
    match home.as_deref().and_then(std::path::Path::to_str) {
        Some(home) if home.len() > 1 => crate::setup_file::hide_home(&text, home),
        _ => text,
    }
}

fn not_passing(checks: &[DoctorCheck]) -> impl Iterator<Item = &DoctorCheck> {
    checks
        .iter()
        .filter(|check| check.state == "fail" || check.state == "warn")
}

impl Catalog {
    /// What a coding agent needs to know about one service that went wrong.
    /// `spec` is absent for a script, which only has a name.
    pub fn failure_report(
        &self,
        project_id: &str,
        name: &str,
        spec: Option<&ServiceSpec>,
        service: &ServiceState,
    ) -> Result<String, CatalogError> {
        let detail = self.get_project(project_id)?;
        let project = detail
            .map(|detail| detail.project)
            .ok_or_else(|| crate::invalid("project does not exist"))?;
        let mut text = String::from("A service in my project failed. Help me find the cause.\n\n");
        let _ = writeln!(text, "Project: {} ({})", project.name, project.root);
        if !project.stacks.is_empty() {
            let _ = writeln!(text, "Stack: {}", project.stacks.join(", "));
        }
        let _ = writeln!(text, "Service: {name}");
        if let Some(spec) = spec {
            let _ = writeln!(
                text,
                "Command: {}",
                command_line(&spec.executable, &spec.args, &spec.cwd)
            );
            if let Some(stop) = &spec.stop {
                let _ = writeln!(
                    text,
                    "Stop command: {}",
                    command_line(&stop.executable, &stop.args, &spec.cwd)
                );
            }
            let _ = writeln!(text, "Run in: {}", folder(&project.root, &spec.cwd));
            if !spec.env_refs.is_empty() {
                let _ = writeln!(
                    text,
                    "Environment variables passed in (values not shared): {}",
                    spec.env_refs.join(", ")
                );
            }
        }
        if let Some(port) = service.port {
            let _ = writeln!(text, "Port: {port}");
        }
        let status = serde_json::to_value(service.health)
            .ok()
            .and_then(|value| value.as_str().map(str::to_string))
            .unwrap_or_default();
        let _ = write!(text, "Status: {status}");
        if let Some(message) = &service.message {
            let _ = write!(text, ". {}", redact_line(message));
        }
        text.push('\n');

        // Copied by the person, who reads it first, so the output is included
        // whatever connected agents may read on their own.
        if service.logs.is_empty() {
            text.push_str("\nIt printed nothing.\n");
        } else {
            let from = service.logs.len().saturating_sub(LOG_LINES);
            text.push_str("\nLast output (secret-looking values hidden):\n~~~\n");
            let hidden = redact_lines(service.logs.iter().map(String::as_str));
            for line in &hidden[from..] {
                let _ = writeln!(text, "{line}");
            }
            text.push_str("~~~\n");
        }

        if let Ok(report) = inspect_project_doctor(std::path::Path::new(&project.root)) {
            let mut wrong = not_passing(&report.checks).peekable();
            if wrong.peek().is_some() {
                text.push_str("\nProject checks that did not pass:\n");
                for check in wrong {
                    let _ = writeln!(text, "- {}: {}", check.label, check.summary);
                    for item in &check.evidence {
                        let _ = writeln!(text, "  - {}", redact_line(item));
                    }
                }
            }
        }
        Ok(private(text))
    }

    /// Everything the next person needs to run a project, as Markdown. Names of
    /// environment variables are listed, never their values.
    pub fn handover_report(&self, project_id: &str) -> Result<String, CatalogError> {
        let detail = self
            .get_project(project_id)?
            .ok_or_else(|| crate::invalid("project does not exist"))?;
        let project = &detail.project;
        let root = std::path::Path::new(&project.root);
        let doctor = inspect_project_doctor(root)?;
        let release = inspect_release_readiness(root)?;
        let profiles = self.list_service_profiles(project_id)?;
        let now = crate::now_seconds();

        let mut text = format!("# {}: handover\n\n", project.name);
        let _ = writeln!(text, "Prepared with Kazorbit on {}.\n", day(now));

        text.push_str("## Overview\n\n");
        if !project.stacks.is_empty() {
            let _ = writeln!(text, "- Built with: {}", project.stacks.join(", "));
        }
        if !detail.components.is_empty() {
            let parts: Vec<String> = detail
                .components
                .iter()
                .map(|part| format!("{} ({})", part.name, folder(&project.root, &part.root)))
                .collect();
            let _ = writeln!(text, "- Parts: {}", parts.join(", "));
        }
        let git = git::inspect(root);
        match git.state {
            git::Inspection::Known => {
                if let Some(url) = git::remote_url(root) {
                    let _ = writeln!(text, "- Repository: {url}");
                } else {
                    text.push_str("- Repository: no remote is set, so ask for a copy of it\n");
                }
                if let Some(branch) = &git.branch {
                    let _ = writeln!(text, "- Branch: {branch}");
                }
                if let Some(commit) = &git.last_commit {
                    let _ = writeln!(
                        text,
                        "- Last commit: {} ({})",
                        redact_line(&commit.subject),
                        day(commit.time)
                    );
                }
                if git.dirty == Some(true) {
                    text.push_str("- **There are changes that have not been committed.**\n");
                }
            }
            git::Inspection::NotRepository => text.push_str("- Not under version control\n"),
            git::Inspection::Unknown => text.push_str("- Version control could not be read\n"),
        }

        text.push_str("\n## What you need\n\n");
        let mut programs: Vec<&str> = profiles
            .iter()
            .flat_map(|profile| &profile.services)
            .map(|service| service.executable.as_str())
            .filter(|program| !program.contains('/'))
            .collect();
        programs.sort_unstable();
        programs.dedup();
        if !programs.is_empty() {
            let _ = writeln!(text, "- Programs: {}", programs.join(", "));
        }
        let mut variables = doctor.required_env_names.clone();
        variables.extend(
            profiles
                .iter()
                .flat_map(|profile| &profile.services)
                .flat_map(|service| service.env_refs.clone()),
        );
        variables.sort();
        variables.dedup();
        if variables.is_empty() {
            text.push_str("- No environment variables were found in the example files\n");
        } else {
            text.push_str("- Environment variables to set (ask for the values separately):\n");
            for name in variables {
                let _ = writeln!(text, "  - `{name}`");
            }
        }

        text.push_str("\n## How to run it\n");
        if profiles.is_empty() {
            text.push_str("\nNo run setup has been saved for this project.\n");
        }
        for profile in &profiles {
            let _ = writeln!(text, "\n### {}\n\nStart these in order.\n", profile.name);
            let order = validate_service_dependencies(&profile.services)?;
            for (index, id) in order.iter().enumerate() {
                let Some(service) = profile.services.iter().find(|s| &s.id == id) else {
                    continue;
                };
                let _ = writeln!(
                    text,
                    "{}. **{}**, in {}\n\n   ~~~\n   {}\n   ~~~",
                    index + 1,
                    service.id,
                    folder(&project.root, &service.cwd),
                    command_line(&service.executable, &service.args, &service.cwd)
                );
                let address = service
                    .url
                    .clone()
                    .or_else(|| service.port.map(|port| format!("http://localhost:{port}")));
                if let Some(address) = address {
                    let _ = writeln!(text, "   - Address: {}", redact_line(&address));
                }
                if let Some(stop) = &service.stop {
                    let _ = writeln!(
                        text,
                        "   - Stop it with `{}`",
                        command_line(&stop.executable, &stop.args, &service.cwd)
                    );
                }
                text.push('\n');
            }
        }

        let tasks = scripts::list(root);
        if !tasks.is_empty() {
            text.push_str("\n## Scripts\n\n");
            for task in tasks {
                let _ = writeln!(
                    text,
                    "- {} ({}): `{}`",
                    task.name,
                    task.source,
                    command_line(&task.executable, &task.args, &task.cwd)
                );
            }
        }

        text.push_str("\n## Checks on the day this was prepared\n\n");
        for check in doctor.checks.iter().filter(|check| check.state != "skip") {
            let word = match check.state.as_str() {
                "pass" => "Passed",
                "warn" => "Needs a look",
                "fail" => "Failed",
                _ => "Not checked",
            };
            let _ = writeln!(text, "- {word}: {}. {}", check.label, check.summary);
        }
        let missing: Vec<&str> = release
            .findings
            .iter()
            .filter(|finding| finding.state != "present" && finding.state != "not-checked")
            .map(|finding| finding.label.as_str())
            .collect();
        if !missing.is_empty() {
            let _ = writeln!(
                text,
                "\nBefore a public release, these still need attention: {}.",
                missing.join(", ")
            );
        }
        Ok(private(text))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_are_written_as_calendar_dates() {
        assert_eq!(day(0), "1970-01-01");
        assert_eq!(day(951_782_400), "2000-02-29");
        assert_eq!(day(1_798_761_599), "2026-12-31");
    }
}
