//! Work out how a project is run on this computer: DDEV, Lando, Sail, Docker
//! Compose, a Procfile or the framework's own dev server.
//!
//! Detection reads bounded files and the list of listening ports. It runs
//! nothing, neither the project's files nor the tools it names.

use crate::env::{find_on_path, runnable};
use crate::platform;
use crate::scripts::{self, package_manager, package_scripts};
use crate::setup_file::shared_setups;
use crate::supervise::validate_service_spec;
use crate::{is_regular_file, read_json, safe_manifest_text, CommandSpec};
use crate::{ReadinessCheck, ServiceSpec};
use serde::{Deserialize, Serialize};
use std::path::Path;

mod build;
mod containers;
mod javascript;
mod processes;
use build::*;
use containers::*;
use javascript::*;
use processes::*;

/// One way to run a project, ready to be saved as a launch profile.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Setup {
    pub id: String,
    pub title: String,
    pub summary: String,
    /// The files this came from.
    pub found: Vec<String>,
    pub services: Vec<ServiceSpec>,
    /// Things to know before starting it.
    pub notes: Vec<String>,
    /// Every program it needs is installed.
    pub ready: bool,
}

/// Say what is missing or already taken on this computer.
fn check(setup: &mut Setup) {
    // A path is relative to the folder the service runs in.
    let installed = |program: &str, cwd: &str| {
        if program.contains(std::path::is_separator) {
            runnable(&Path::new(cwd).join(program)).is_some()
        } else {
            find_on_path(program).is_some()
        }
    };
    let mut missing: Vec<&str> = Vec::new();
    let mut busy = Vec::new();
    for service in &setup.services {
        let program = service.executable.as_str();
        if !installed(program, &service.cwd) && !missing.contains(&program) {
            missing.push(program);
        }
        if let Some(port) = service.port {
            if platform::port_listening(port) {
                busy.push(port);
            }
        }
    }
    setup.ready = missing.is_empty();
    let mut notes: Vec<String> = missing
        .iter()
        .map(|program| format!("{program} was not found on this computer."))
        .collect();
    notes.extend(busy.iter().map(|port| {
        format!("Something is already listening on port {port}. Stop it before starting.")
    }));
    notes.append(&mut setup.notes);
    setup.notes = notes;
}

/// Every way this project appears to be run, the most likely first.
pub(crate) fn detect_setups(root: &Path) -> Vec<Setup> {
    let mut setups: Vec<Setup> = [
        ddev(root),
        lando(root),
        sail(root),
        procfile(root),
        local(root),
        composer_dev(root),
    ]
    .into_iter()
    .flatten()
    .collect();
    add_supabase(root, &mut setups);
    // A Sail project's Compose file is the same containers without Sail's setup.
    if setups.iter().all(|setup| setup.id != "sail") {
        setups.extend(compose(root));
    }
    // Only offer what would be accepted when saved.
    setups.retain(|setup| {
        setup
            .services
            .iter()
            .all(|service| validate_service_spec(service).is_ok())
    });
    setups.iter_mut().for_each(check);
    // Stable: what can run now comes before what needs something installed.
    setups.sort_by_key(|setup| !setup.ready);
    // What the project's own people wrote down comes first; a file that cannot
    // be used is only mentioned last.
    let (mut shared, broken): (Vec<Setup>, Vec<Setup>) = shared_setups(root)
        .into_iter()
        .partition(|setup| !setup.services.is_empty());
    shared.iter_mut().for_each(check);
    shared.extend(setups);
    shared.extend(broken);
    shared
}

#[cfg(test)]
mod tests;
