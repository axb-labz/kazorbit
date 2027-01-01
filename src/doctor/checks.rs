//! The individual checks.

use super::*;

pub(super) fn check(
    id: &str,
    label: &str,
    state: &str,
    summary: &str,
    evidence: Vec<String>,
    fix_preview: &str,
) -> DoctorCheck {
    DoctorCheck {
        id: id.into(),
        label: label.into(),
        state: state.into(),
        summary: summary.into(),
        evidence,
        // Advice only belongs beside something that needs doing.
        fix_preview: matches!(state, "warn" | "fail").then(|| fix_preview.into()),
    }
}

/// Whether the project describes containers that may hold its tools.
fn in_containers(root: &Path) -> bool {
    [".ddev/config.yaml", ".lando.yml"]
        .into_iter()
        .chain(crate::COMPOSE_FILES)
        .any(|name| is_regular_file(&root.join(name)))
}

pub(super) fn tools_check(
    root: &Path,
    mode: ProbeMode,
    manifests: &Manifests,
    manager: Option<&str>,
    manager_issue: Option<&str>,
) -> DoctorCheck {
    const FIX: &str = "Install it, then run the checks again.";
    let mut required = BTreeSet::new();
    if manifests.package.is_some() {
        required.insert("node");
        required.extend(manager);
    }
    if manifests.cargo_valid {
        required.insert("cargo");
    }
    if manifests.python {
        required.insert(env::PYTHON);
    }
    if manifests.composer_valid {
        required.insert("php");
    }
    for (marker, tool) in [("go.mod", "go"), ("pubspec.yaml", "flutter")] {
        if is_regular_file(&root.join(marker)) {
            required.insert(tool);
        }
    }
    let invalid_manifest = manifests.malformed();
    let mut evidence = Vec::new();
    let mut missing = false;
    let mut indeterminate = false;
    for tool in &required {
        if mode == ProbeMode::Passive {
            evidence.push(format!("{tool}: not-checked (passive snapshot)"));
            indeterminate = true;
            continue;
        }
        // `flutter --version` can take a long time and update itself.
        let probe = if *tool == "flutter" {
            find_tool(tool, ProbeMode::Presence)
        } else {
            match (find_tool(tool, mode), *tool) {
                (ToolProbe::Missing, "python3") => find_tool("python", mode),
                (probe, _) => probe,
            }
        };
        evidence.push(format!("{tool}: {}", probe_evidence(&probe)));
        match probe {
            ToolProbe::Available(_) => {}
            ToolProbe::Missing => missing = true,
            ToolProbe::Failed | ToolProbe::TimedOut => indeterminate = true,
        }
    }
    if let Some(issue) = manager_issue {
        evidence.push(format!("package manager: {issue}"));
    }
    if invalid_manifest {
        evidence.push(
            "Tool requirements could not be derived safely from a malformed manifest.".into(),
        );
    }
    let (state, summary) = if invalid_manifest || manager_issue.is_some() {
        (
            "unknown",
            "The tools this project needs could not be worked out from its files.",
        )
    } else if missing && in_containers(root) {
        (
            "warn",
            "A tool named here is not installed. The project's containers may provide it.",
        )
    } else if missing {
        ("fail", "A tool this project needs is not installed.")
    } else if indeterminate && mode == ProbeMode::Passive {
        ("unknown", "Tools were not checked.")
    } else if indeterminate {
        (
            "unknown",
            "A tool did not answer in time, so it may or may not work.",
        )
    } else if required.is_empty() {
        ("skip", "Nothing here names a tool the project needs.")
    } else {
        ("pass", "Every tool this project needs is installed.")
    };
    check("tools", "Tools", state, summary, evidence, FIX)
}

pub(super) fn lockfiles(root: &Path) -> Vec<(&'static str, &'static str)> {
    [
        ("package-lock.json", "npm"),
        ("pnpm-lock.yaml", "pnpm"),
        ("yarn.lock", "yarn"),
        ("bun.lock", "bun"),
        ("bun.lockb", "bun"),
        ("Cargo.lock", "cargo"),
        ("poetry.lock", "poetry"),
        ("Pipfile.lock", "pipenv"),
        ("uv.lock", "uv"),
        ("composer.lock", "composer"),
        ("pubspec.lock", "pub"),
        ("go.sum", "go"),
        ("Gemfile.lock", "bundler"),
    ]
    .into_iter()
    .filter(|(name, _)| is_regular_file(&root.join(name)))
    .collect()
}

pub(super) fn resolve_package_manager(
    package: &serde_json::Value,
    lockfiles: &[(&str, &str)],
) -> Result<Option<String>, String> {
    if let Some(declared) = package.get("packageManager") {
        return declared
            .as_str()
            .and_then(|value| value.split('@').next())
            .filter(|name| SUPPORTED_JS_PACKAGE_MANAGERS.contains(name))
            .map(|name| Some(name.to_string()))
            .ok_or_else(|| "packageManager is present but invalid or unsupported".into());
    }
    let managers: BTreeSet<&str> = lockfiles
        .iter()
        .map(|(_, manager)| *manager)
        .filter(|manager| SUPPORTED_JS_PACKAGE_MANAGERS.contains(manager))
        .collect();
    if managers.len() > 1 {
        return Err(format!(
            "packageManager is absent and lockfiles are ambiguous: {}",
            managers.into_iter().collect::<Vec<_>>().join(", ")
        ));
    }
    Ok(managers.into_iter().next().map(str::to_string))
}

pub(super) fn dependency_check(
    root: &Path,
    manifests: &Manifests,
    lockfiles: &[(&str, &str)],
    manager: Option<&str>,
    manager_issue: Option<&str>,
) -> DoctorCheck {
    let mut evidence = Vec::new();
    if manifests.malformed() {
        evidence.push(
            "Dependency manifest is malformed or unreadable; dependency counts are withheld."
                .into(),
        );
    } else {
        if let Some(value) = &manifests.package {
            let count: usize = [
                "dependencies",
                "devDependencies",
                "peerDependencies",
                "optionalDependencies",
            ]
            .iter()
            .filter_map(|field| value.get(field).and_then(serde_json::Value::as_object))
            .map(serde_json::Map::len)
            .sum();
            evidence.push(format!("package.json dependencies: {count}"));
            if count > 0 {
                evidence.push(format!(
                    "node_modules: {}",
                    if root.join("node_modules").is_dir() {
                        "installed"
                    } else {
                        "not installed here"
                    }
                ));
            }
        }
        if manifests.cargo_valid {
            evidence.push("Cargo.toml manifest detected".into());
        }
        if manifests.python {
            evidence.push("Python dependency manifest detected".into());
        }
        if manifests.composer_valid {
            evidence.push("composer.json manifest detected".into());
            if !is_regular_file(&root.join("vendor/autoload.php")) {
                evidence.push("vendor: not installed".into());
            }
        }
        for name in ["pubspec.yaml", "go.mod", "Gemfile"] {
            if is_regular_file(&root.join(name)) {
                evidence.push(format!("{name} manifest detected"));
            }
        }
    }
    if let Some(issue) = manager_issue {
        evidence.push(format!("package manager: {issue}"));
    }
    let javascript: Vec<&str> = lockfiles
        .iter()
        .map(|(_, manager)| *manager)
        .filter(|manager| SUPPORTED_JS_PACKAGE_MANAGERS.contains(manager))
        .collect();
    let matching = manager.is_none_or(|manager| javascript.contains(&manager));
    let supported = if manifests.package_present {
        !javascript.is_empty() && matching
    } else {
        !lockfiles.is_empty()
    };
    let (state, summary) = if manifests.malformed() || manager_issue.is_some() {
        ("unknown", "A dependency file could not be read.")
    } else if evidence.is_empty() {
        ("skip", "No dependency file was found.")
    } else if supported {
        ("pass", "A lockfile is in place.")
    } else if !matching && !javascript.is_empty() {
        (
            "warn",
            "The lockfile is for a different package manager than the project names.",
        )
    } else {
        ("warn", "No lockfile. Commit one so installs match.")
    };
    let mut found: Vec<String> = lockfiles
        .iter()
        .map(|(name, manager)| format!("{name} ({manager})"))
        .collect();
    if found.is_empty() {
        if !evidence.is_empty() {
            evidence.push("No supported lockfile detected.".into());
        }
    } else {
        found.sort();
        evidence.push(format!("Lockfiles: {}", found.join(", ")));
    }
    check(
        "dependencies",
        "Dependencies",
        state,
        summary,
        evidence,
        "Install once with the package manager you mean to use, then commit its lockfile.",
    )
}

pub(super) fn environment_check(names: &[String]) -> DoctorCheck {
    let (state, summary, evidence) = if names.is_empty() {
        (
            "skip",
            "No example environment file, so there are no names to check.",
            Vec::new(),
        )
    } else {
        (
            "pass",
            "Names read from the example file. Values are not kept.",
            vec![format!("Names: {}", names.join(", "))],
        )
    };
    check(
        "environment",
        "Environment names",
        state,
        summary,
        evidence,
        "",
    )
}

pub(super) fn ports_check(
    root: &Path,
    mode: ProbeMode,
    package: Option<&serde_json::Value>,
) -> DoctorCheck {
    let ports = collect_declared_ports(root, package);
    let listening = if mode == ProbeMode::Runtime && !ports.is_empty() {
        crate::machine::listening_ports()
    } else {
        Vec::new()
    };
    let mut taken = false;
    let evidence: Vec<String> = ports
        .iter()
        .map(|port| {
            if mode != ProbeMode::Runtime {
                return format!("{port}: not checked");
            }
            match listening.iter().find(|found| found.port == *port) {
                None => format!("{port}: free"),
                // The project's own server, running as it should be.
                Some(found)
                    if found
                        .cwd
                        .as_deref()
                        .is_some_and(|cwd| Path::new(cwd).starts_with(root)) =>
                {
                    format!("{port}: in use by this project")
                }
                // Docker's own process holds it, and does not say who it is.
                Some(found) if found.process.is_empty() && in_containers(root) => {
                    format!("{port}: in use, perhaps by this project's containers")
                }
                Some(found) => {
                    taken = true;
                    match found.process.as_str() {
                        "" => format!("{port}: taken"),
                        process => format!("{port}: taken by {process}"),
                    }
                }
            }
        })
        .collect();
    let (state, summary) = if ports.is_empty() {
        ("skip", "The project does not name a port.")
    } else if mode != ProbeMode::Runtime {
        ("unknown", "Ports were not checked.")
    } else if taken {
        (
            "warn",
            "A port this project uses is taken. See Toolkit > Diagnose > Ports.",
        )
    } else {
        ("pass", "Nothing else holds the ports this project uses.")
    };
    check(
        "ports",
        "Ports",
        state,
        summary,
        evidence,
        "Stop the other program, or give this project a different port.",
    )
}

pub(super) fn docker_check(root: &Path, mode: ProbeMode) -> DoctorCheck {
    let compose: Vec<&str> = crate::COMPOSE_FILES
        .into_iter()
        .filter(|name| is_regular_file(&root.join(name)))
        .collect();
    let mut evidence = if compose.is_empty() {
        Vec::new()
    } else {
        vec![format!("Compose file: {}", compose.join(", "))]
    };
    let (state, summary) = if compose.is_empty() {
        ("skip", "No Compose file, so Docker is not needed.")
    } else if mode == ProbeMode::Passive {
        evidence.push("docker: not checked".into());
        ("unknown", "Docker was not checked.")
    } else {
        let probe = find_tool("docker", mode);
        evidence.push(format!("docker: {}", probe_evidence(&probe)));
        match probe {
            ToolProbe::Available(_) => ("pass", "Docker is installed."),
            ToolProbe::Missing => (
                "fail",
                "There is a Compose file, but Docker is not installed.",
            ),
            _ => ("unknown", "Docker did not answer in time."),
        }
    };
    check(
        "docker",
        "Docker",
        state,
        summary,
        evidence,
        "Install Docker, then run the checks again.",
    )
}

pub(super) fn git_check(root: &Path, mode: ProbeMode) -> DoctorCheck {
    let (state, summary, evidence) = if mode != ProbeMode::Runtime {
        ("unknown", "Git status was not checked.", Vec::new())
    } else {
        let git = git::inspect(root);
        let branch = format!(
            "Branch: {}",
            git.branch.unwrap_or_else(|| "detached HEAD".into())
        );
        match (git.state, git.dirty) {
            (Inspection::Known, Some(false)) => ("pass", "Everything is committed.", vec![branch]),
            (Inspection::Known, _) => ("warn", "Some changes are not committed.", vec![branch]),
            (Inspection::NotRepository, _) => ("warn", "Not a Git repository.", Vec::new()),
            (Inspection::Unknown, _) => ("unknown", "Git status could not be read.", Vec::new()),
        }
    };
    let fix = if summary == "Not a Git repository." {
        "Start one with git init."
    } else {
        "Commit them so they are kept."
    };
    check("git", "Git", state, summary, evidence, fix)
}
