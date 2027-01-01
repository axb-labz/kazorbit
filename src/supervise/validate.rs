//! What a saved service may contain, checked when saved and again when started.

use super::*;

pub(crate) fn validate_command_text(value: &str, field: &str) -> Result<(), CatalogError> {
    if value.is_empty()
        || value.chars().any(|character| {
            character.is_control() || matches!(character, ';' | '|' | '&' | '>' | '<' | '`' | '$')
        })
    {
        return Err(invalid(format!(
            "{field} contains shell syntax or control characters"
        )));
    }
    Ok(())
}

pub(crate) fn valid_reference_name(value: &str) -> bool {
    let mut characters = value.chars();
    characters
        .next()
        .is_some_and(|character| character == '_' || character.is_ascii_alphabetic())
        && characters.all(|character| character == '_' || character.is_ascii_alphanumeric())
}

pub(crate) fn normalize_env_refs(values: &[String]) -> Result<Vec<String>, CatalogError> {
    let mut refs: Vec<String> = Vec::new();
    for value in values {
        let value = value.trim();
        if !valid_reference_name(value) {
            return Err(invalid(
                "environment references must be variable names, never values",
            ));
        }
        if !refs.iter().any(|existing| existing == value) {
            refs.push(value.to_string());
        }
    }
    Ok(refs)
}

/// Commands Kazorbit refuses to launch. This is a guard against accidents, not
/// a sandbox: a script can still do anything the user's account can.
pub(crate) fn blocked_service_action(executable: &str, args: &[String]) -> Option<&'static str> {
    // The program's name alone: no folders, and no extension Windows adds.
    let program_name = |value: &str| {
        let name = value
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(value)
            .to_ascii_lowercase();
        let name = name.trim_end_matches([' ', '.']);
        [".exe", ".cmd", ".bat", ".com"]
            .iter()
            .find_map(|extension| name.strip_suffix(extension))
            .unwrap_or(name)
            .to_string()
    };
    let executable = program_name(executable);
    let shell = |name: &str| {
        let name = program_name(name);
        matches!(
            name.as_str(),
            "sh" | "bash"
                | "zsh"
                | "fish"
                | "dash"
                | "ksh"
                | "mksh"
                | "ash"
                | "csh"
                | "tcsh"
                | "cmd"
                | "powershell"
                | "pwsh"
                | "wsl"
        )
    };
    // These run whatever program they are handed.
    let wrapper = matches!(
        executable.as_str(),
        "env" | "nice" | "nohup" | "setsid" | "timeout" | "stdbuf" | "xargs" | "busybox"
    );
    if shell(&executable) || (wrapper && args.iter().any(|argument| shell(argument))) {
        return Some("shell wrappers are not allowed");
    }
    args.iter()
        .find_map(|argument| match argument.to_ascii_lowercase().as_str() {
            "install" | "uninstall" => Some("dependency installation is not allowed"),
            "migrate" | "migration" => Some("database migration is not allowed"),
            "deploy" | "production" | "prod" | "publish" | "push" => {
                Some("production or publication commands are not allowed")
            }
            "delete" | "destroy" | "reset" | "drop" | "clean" => {
                Some("destructive commands are not allowed")
            }
            _ => None,
        })
}

pub fn validate_service_dependencies(
    services: &[ServiceSpec],
) -> Result<Vec<String>, CatalogError> {
    let mut ids = HashSet::new();
    for service in services {
        if service.id.trim().is_empty() || !ids.insert(service.id.as_str()) {
            return Err(invalid("service ids must be unique and non-empty"));
        }
    }
    let mut indegree: HashMap<&str, usize> = ids.iter().map(|id| (*id, 0)).collect();
    let mut dependents: HashMap<&str, Vec<&str>> = HashMap::new();
    for service in services {
        for dependency in &service.depends_on {
            if !ids.contains(dependency.as_str()) {
                return Err(invalid(format!(
                    "service '{}' depends on unknown service '{dependency}'",
                    service.id
                )));
            }
            *indegree.entry(service.id.as_str()).or_default() += 1;
            dependents
                .entry(dependency.as_str())
                .or_default()
                .push(service.id.as_str());
        }
    }
    let mut queue: VecDeque<&str> = services
        .iter()
        .map(|service| service.id.as_str())
        .filter(|id| indegree[id] == 0)
        .collect();
    let mut order = Vec::with_capacity(services.len());
    while let Some(id) = queue.pop_front() {
        order.push(id.to_string());
        for child in dependents.get(id).into_iter().flatten() {
            if let Some(degree) = indegree.get_mut(child) {
                *degree -= 1;
                if *degree == 0 {
                    queue.push_back(child);
                }
            }
        }
    }
    if order.len() != services.len() {
        return Err(invalid("service dependency graph contains a cycle"));
    }
    Ok(order)
}

/// Checks that do not depend on which tools are installed right now.
pub(crate) fn validate_service_spec(service: &ServiceSpec) -> Result<(), CatalogError> {
    validate_command_text(&service.executable, "executable")?;
    if service.args.iter().any(|argument| argument.contains('\0')) {
        return Err(invalid("arguments must not contain NUL characters"));
    }
    if let Some(reason) = blocked_service_action(&service.executable, &service.args) {
        return Err(invalid(format!("profile action not allowed: {reason}")));
    }
    if let Some(stop) = &service.stop {
        validate_command_text(&stop.executable, "stop command")?;
        if stop.args.iter().any(|argument| argument.contains('\0')) {
            return Err(invalid("arguments must not contain NUL characters"));
        }
        if let Some(reason) = blocked_service_action(&stop.executable, &stop.args) {
            return Err(invalid(format!("stop command not allowed: {reason}")));
        }
    }
    if service.background && service.stop.is_none() {
        return Err(invalid(format!(
            "service '{}' finishes on its own, so it needs a stop command",
            service.id
        )));
    }
    if service.background && service.readiness.is_some() {
        return Err(invalid(
            "a service whose start command finishes is ready when it finishes, without a port check",
        ));
    }
    if let Some(url) = &service.url {
        if !crate::desktop::is_local_url(url) {
            return Err(invalid(format!(
                "'{url}' is not an address on this computer"
            )));
        }
    }
    if service.env_refs != normalize_env_refs(&service.env_refs)? {
        return Err(invalid("profile environment references are invalid"));
    }
    if let Some(check) = &service.readiness {
        if readiness_address(&check.host).is_none() {
            return Err(invalid("readiness host must be localhost or an IP address"));
        }
        if service.port != Some(check.port) {
            return Err(invalid(
                "service.port must be declared and match readiness.port",
            ));
        }
    }
    Ok(())
}

pub(super) struct VerifiedDirectory {
    pub(super) canonical: PathBuf,
    pub(super) handle: fs::File,
}

pub(super) fn open_verified_directory(
    path: &Path,
    parent: Option<&Path>,
) -> Result<VerifiedDirectory, CatalogError> {
    let outside = || invalid_path("service working directory must stay inside the project root");
    let expected = canonical_directory(path)?;
    if parent.is_some_and(|parent| !expected.starts_with(parent)) {
        return Err(outside());
    }
    let handle = platform::open_directory(&expected)?;
    if !platform::still_held(&handle, &expected) {
        return Err(outside());
    }
    Ok(VerifiedDirectory {
        canonical: expected,
        handle,
    })
}

/// A tool name is looked up on the toolchain PATH. A path may be absolute, or
/// relative to the working directory as long as it stays inside the project.
pub(crate) fn resolve_executable(
    executable: &str,
    cwd: &Path,
    root: &Path,
) -> Result<PathBuf, CatalogError> {
    let missing = || invalid_path(format!("executable '{executable}' was not found"));
    if !executable.contains(std::path::is_separator) {
        return env::find_on_path(executable).ok_or_else(missing);
    }
    let path = Path::new(executable);
    if path.is_absolute() {
        return env::runnable(path).ok_or_else(missing);
    }
    let candidate = env::runnable(&cwd.join(path)).ok_or_else(missing)?;
    // The program must be in the project, though it may be a link out of it, as
    // `python` in a virtual environment is.
    let folder = candidate
        .parent()
        .and_then(|folder| platform::canonicalize(folder).ok());
    let canonical = platform::canonicalize(&candidate).map_err(|_| missing())?;
    if !folder.is_some_and(|folder| folder.starts_with(root))
        || !env::is_executable_file(&canonical)
    {
        return Err(missing());
    }
    // Windows gets the resolved path, without the mixed separators.
    Ok(if cfg!(windows) { canonical } else { candidate })
}

/// Check everything that can be checked before anything is started.
pub(super) fn preflight(
    service: &ServiceSpec,
    root: &VerifiedDirectory,
) -> Result<(), CatalogError> {
    validate_service_spec(service)?;
    let cwd = open_verified_directory(Path::new(&service.cwd), Some(&root.canonical))?;
    resolve_executable(&service.executable, &cwd.canonical, &root.canonical)?;
    if let Some(stop) = &service.stop {
        resolve_executable(&stop.executable, &cwd.canonical, &root.canonical)?;
    }
    if let Some(reference) = service
        .env_refs
        .iter()
        .find(|reference| std::env::var_os(reference).is_none())
    {
        return Err(invalid(format!(
            "environment reference '{reference}' is not set"
        )));
    }
    Ok(())
}
