//! `kazorbit.json`: how a project is run, kept with the project so the next
//! person does not have to work it out.
//!
//! The file arrives with someone else's code, so it is treated as untrusted:
//! it is only ever offered for review, every command in it is shown, and
//! nothing in it runs until the person saves it and presses start.

use crate::redact::redact_line;
use crate::supervise::{validate_service_dependencies, validate_service_spec};
use crate::{invalid, safe_manifest_text, unique_id, CatalogError};
use crate::{CommandSpec, ReadinessCheck, ServiceProfileSummary, ServiceSpec, Setup};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Component, Path};

pub(crate) const SETUP_FILE: &str = "kazorbit.json";
const VERSION: u32 = 1;
const MAX_PROFILES: usize = 20;
const MAX_SERVICES: usize = 50;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SetupFile {
    kazorbit: u32,
    profiles: Vec<SharedProfile>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SharedProfile {
    name: String,
    services: Vec<SharedService>,
}

/// A service with its folder written relative to the project.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SharedService {
    id: String,
    executable: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    args: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    cwd: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    env_refs: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    depends_on: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    port: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    readiness: Option<ReadinessCheck>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stop: Option<CommandSpec>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    background: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    url: Option<String>,
}

fn card(id: String, title: String, summary: &str) -> Setup {
    Setup {
        id,
        title,
        summary: summary.to_string(),
        found: vec![SETUP_FILE.to_string()],
        services: Vec::new(),
        notes: Vec::new(),
        ready: true,
    }
}

/// The setups a project brings with it. A file that cannot be used comes back
/// as one card with no services, saying why.
pub(crate) fn shared_setups(root: &Path) -> Vec<Setup> {
    if std::fs::symlink_metadata(root.join(SETUP_FILE)).is_err() {
        return Vec::new();
    }
    read(root).unwrap_or_else(|reason| {
        let mut broken = card(
            "shared-broken".into(),
            format!("{SETUP_FILE} could not be used"),
            "Fix the file, or set the project up another way.",
        );
        broken.notes.push(reason);
        broken.ready = false;
        vec![broken]
    })
}

fn read(root: &Path) -> Result<Vec<Setup>, String> {
    let text = safe_manifest_text(&root.join(SETUP_FILE))
        .ok_or("It is not a plain text file of a reasonable size.")?;
    let file: SetupFile = serde_json::from_str(&text).map_err(|error| error.to_string())?;
    if file.kazorbit != VERSION {
        return Err("It was written for a different version of Kazorbit.".into());
    }
    if file.profiles.is_empty() || file.profiles.len() > MAX_PROFILES {
        return Err(format!("It needs between 1 and {MAX_PROFILES} profiles."));
    }
    file.profiles
        .into_iter()
        .enumerate()
        .map(|(index, profile)| setup_from(root, index, profile))
        .collect()
}

/// Characters that can make a command read differently from what would run.
fn disguises(text: &str) -> bool {
    text.chars().any(|c| {
        c.is_control()
            || matches!(c, '\u{ad}' | '\u{61c}' | '\u{2060}'..='\u{2064}' | '\u{e0000}'..='\u{e007f}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
    })
}

fn setup_from(root: &Path, index: usize, profile: SharedProfile) -> Result<Setup, String> {
    let name = profile.name.trim().to_string();
    if name.is_empty() || name.chars().count() > 160 || disguises(&name) {
        return Err("Every profile needs a short, plain name.".into());
    }
    if profile.services.is_empty() || profile.services.len() > MAX_SERVICES {
        return Err(format!(
            "“{name}” needs between 1 and {MAX_SERVICES} services."
        ));
    }
    let mut services = Vec::new();
    let mut variables: Vec<String> = Vec::new();
    for shared in profile.services {
        let strings = std::iter::once(&shared.id)
            .chain([&shared.executable, &shared.cwd])
            .chain(&shared.args)
            .chain(&shared.depends_on)
            .chain(shared.url.as_ref())
            .chain(
                shared
                    .stop
                    .iter()
                    .flat_map(|stop| std::iter::once(&stop.executable).chain(&stop.args)),
            );
        if strings.into_iter().any(|text| disguises(text)) {
            return Err("It contains hidden or control characters.".into());
        }
        if let Some(check) = &shared.readiness {
            if !matches!(check.host.as_str(), "localhost" | "127.0.0.1" | "::1") {
                return Err("A port check may only look at this computer.".into());
            }
        }
        let folder = Path::new(&shared.cwd);
        let inside = folder
            .components()
            .all(|part| matches!(part, Component::Normal(_) | Component::CurDir));
        let cwd = inside
            .then(|| crate::platform::canonicalize(root.join(folder)).ok())
            .flatten()
            .filter(|path| path.is_dir() && path.starts_with(root))
            .ok_or_else(|| format!("“{}” is not a folder in this project.", shared.cwd))?;
        for variable in &shared.env_refs {
            if !variables.contains(variable) {
                variables.push(variable.clone());
            }
        }
        let service = ServiceSpec {
            id: shared.id,
            executable: shared.executable,
            args: shared.args,
            cwd: cwd.to_string_lossy().into_owned(),
            env_refs: shared.env_refs,
            depends_on: shared.depends_on,
            readiness: shared.readiness,
            port: shared.port,
            stop: shared.stop,
            background: shared.background,
            url: shared.url,
        };
        validate_service_spec(&service).map_err(|error| error.to_string())?;
        services.push(service);
    }
    validate_service_dependencies(&services).map_err(|error| error.to_string())?;
    let mut setup = card(
        format!("shared-{index}"),
        name,
        "Saved with this project, in kazorbit.json.",
    );
    setup
        .notes
        .push("These commands came with the project. Read them before you start it.".into());
    if !variables.is_empty() {
        setup.notes.push(format!(
            "It passes these variables from your environment: {}.",
            variables.join(", ")
        ));
    }
    setup.services = services;
    Ok(setup)
}

/// A relative path as it is written in a file that others will read.
fn portable(path: &Path) -> String {
    let path = path.to_string_lossy();
    if cfg!(windows) {
        path.replace('\\', "/")
    } else {
        path.into_owned()
    }
}

/// `text` with the home folder written as `~`. It names whoever owns the computer.
pub(crate) fn hide_home(text: &str, home: &str) -> String {
    replace_path(text, home, "~", cfg!(windows))
}

/// Windows writes one folder with either slash and in any case.
fn replace_path(text: &str, path: &str, with: &str, windows: bool) -> String {
    let fold = |value: &str| {
        if windows {
            value.to_ascii_lowercase().replace('\\', "/")
        } else {
            value.to_string()
        }
    };
    // Folding keeps every byte where it was, so positions carry over.
    let (folded, wanted) = (fold(text), fold(path));
    let mut written = String::new();
    let mut from = 0;
    for (at, _) in folded.match_indices(&wanted) {
        // `/home/ada` is not the start of `/home/adam` or `/home/ada.old`.
        let part = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_');
        let after = &folded[at + wanted.len()..];
        let longer = after.starts_with(part)
            || after
                .strip_prefix('.')
                .is_some_and(|rest| rest.starts_with(part));
        if longer {
            continue;
        }
        written.push_str(&text[from..at]);
        written.push_str(with);
        from = at + wanted.len();
    }
    written.push_str(&text[from..]);
    written
}

/// A service as it should be written for other people, or why it cannot be.
fn shareable(root: &Path, home: &str, service: &ServiceSpec) -> Result<SharedService, String> {
    let cwd = Path::new(&service.cwd);
    let folder = cwd
        .strip_prefix(root)
        .map_err(|_| "its folder is outside the project".to_string())?;
    // A program kept inside the project is named from where it is run.
    let relative = |program: &str| match Path::new(program).strip_prefix(cwd) {
        Ok(rest) if Path::new(program).is_absolute() => format!("./{}", portable(rest)),
        _ => program.to_string(),
    };
    let executable = relative(&service.executable);
    let stop = service.stop.as_ref().map(|stop| CommandSpec {
        executable: relative(&stop.executable),
        args: stop.args.clone(),
    });
    let mut commands = vec![(&executable, &service.args)];
    if let Some(stop) = &stop {
        commands.push((&stop.executable, &stop.args));
    }
    for (program, args) in commands {
        let line = std::iter::once(program)
            .chain(args)
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join(" ");
        if home.len() > 1 && hide_home(&line, home) != line {
            return Err("it uses a path that only exists on your computer".into());
        }
        if redact_line(&line) != line {
            return Err("it appears to contain a password or key".into());
        }
    }
    if let Some(url) = &service.url {
        if redact_line(url) != *url {
            return Err("its address appears to contain a password or key".into());
        }
    }
    Ok(SharedService {
        id: service.id.clone(),
        executable,
        args: service.args.clone(),
        cwd: portable(folder),
        env_refs: service.env_refs.clone(),
        depends_on: service.depends_on.clone(),
        port: service.port,
        readiness: service.readiness.clone(),
        stop,
        background: service.background,
        url: service.url.clone(),
    })
}

/// Write the saved profiles into the project. Returns `false`, changing
/// nothing, when the file is already there and `replace` was not asked for.
pub(crate) fn write_setup_file(
    root: &Path,
    profiles: &[ServiceProfileSummary],
    replace: bool,
) -> Result<bool, CatalogError> {
    if profiles.is_empty() {
        return Err(invalid("set up how the project runs before saving a file"));
    }
    let home = crate::platform::home_dir()
        .map(|home| home.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut shared = Vec::new();
    for profile in profiles {
        let services = profile
            .services
            .iter()
            .map(|service| {
                shareable(root, &home, service).map_err(|reason| {
                    invalid(format!(
                        "“{}” in “{}” cannot be shared: {reason}",
                        service.id, profile.name
                    ))
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        shared.push(SharedProfile {
            name: profile.name.clone(),
            services,
        });
    }
    let file = SetupFile {
        kazorbit: VERSION,
        profiles: shared,
    };
    let mut text =
        serde_json::to_string_pretty(&file).map_err(|error| invalid(error.to_string()))?;
    text.push('\n');

    let target = root.join(SETUP_FILE);
    if let Ok(existing) = std::fs::symlink_metadata(&target) {
        if !existing.file_type().is_file() {
            return Err(invalid("kazorbit.json exists and is not a plain file"));
        }
        if !replace {
            return Ok(false);
        }
    }
    // Written beside it and moved into place, so it is never left half written.
    let draft = root.join(format!(".{SETUP_FILE}.{}", unique_id("draft")));
    let written = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&draft)
        .and_then(|mut file| file.write_all(text.as_bytes()))
        .and_then(|()| std::fs::rename(&draft, &target));
    if written.is_err() {
        let _ = std::fs::remove_file(&draft);
    }
    written?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_home_folder_is_found_however_windows_writes_it() {
        let home = r"C:\Users\Ada";
        let text = r"c:\users\ada\app and C:/Users/Ada/tools";
        assert_eq!(replace_path(text, home, "~", true), r"~\app and ~/tools");
        assert_eq!(replace_path(text, home, "~", false), text);
        assert_eq!(
            replace_path("/home/adam/x /home/ada/app", "/home/ada", "~", false),
            "/home/adam/x ~/app"
        );
        assert_eq!(
            replace_path("/home/ada.old/x is in /home/ada.", "/home/ada", "~", false),
            "/home/ada.old/x is in ~."
        );
    }
}
