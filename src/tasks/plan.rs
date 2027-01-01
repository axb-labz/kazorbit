//! The commands each kind of task would run.

use super::*;

pub(super) fn step(root: &Path, dir: &Path, program: &str, args: &[&str]) -> Step {
    Step {
        folder: dir
            .strip_prefix(root)
            .map(|relative| relative.display().to_string())
            .unwrap_or_default(),
        command: std::iter::once(program)
            .chain(args.iter().copied())
            .collect::<Vec<_>>()
            .join(" "),
        dir: dir.to_path_buf(),
        program: program.to_string(),
        args: args.iter().map(|arg| arg.to_string()).collect(),
    }
}

/// A read that runs from the filesystem root, naming the file it is about.
/// Cargo takes aliases, compilers and toolchains from whatever folder it is
/// started in, so a check is never started inside the project.
pub(super) fn outside(
    root: &Path,
    dir: &Path,
    program: &str,
    args: &[&str],
    option: &str,
    file: &Path,
) -> Step {
    let mut made = step(root, dir, program, args);
    made.dir = PathBuf::from("/");
    made.args
        .extend([option.to_string(), file.display().to_string()]);
    made
}

pub(super) fn has_config_dependencies(dir: &Path) -> bool {
    ["package.json", "pnpm-workspace.yaml"].iter().any(|name| {
        safe_manifest_text(&dir.join(name)).is_some_and(|text| text.contains("configDependencies"))
    })
}

/// Keeps pnpm from running the project's `.pnpmfile.cjs`. Written as a setting:
/// pnpm 9 refuses `--ignore-pnpmfile` here, and newer ones do not read it from
/// the environment.
const NO_PNPMFILE: &str = "--config.ignore-pnpmfile=true";

pub(super) const NODE_LOCKS: [&str; 6] = [
    "package-lock.json",
    "npm-shrinkwrap.json",
    "pnpm-lock.yaml",
    "yarn.lock",
    "bun.lock",
    "bun.lockb",
];

/// The commands a dependency task would run, one per folder that declares any,
/// and what a check has to leave out. A clean result must never stand for code
/// that was not looked at.
pub(super) fn dependency_steps(root: &Path, kind: TaskKind) -> (Vec<Step>, Vec<String>) {
    let has = |dir: &Path, name: &str| is_regular_file(&dir.join(name));
    let mut dirs = vec![root.to_path_buf()];
    dirs.extend(detect::nested_projects(root));
    let mut steps = Vec::new();
    let mut skipped = Vec::new();
    let checking = matches!(kind, TaskKind::Audit | TaskKind::Outdated);
    for dir in &dirs {
        let top = dir == root;
        let folder = dir
            .strip_prefix(root)
            .ok()
            .filter(|relative| !relative.as_os_str().is_empty())
            .map(|relative| format!("{}/", relative.display()))
            .unwrap_or_default();
        let mut skip = |manifest: &str, why: &str| {
            if checking {
                skipped.push(format!("{folder}{manifest} ({why})"));
            }
        };
        let own_lock = NODE_LOCKS.iter().any(|lock| has(dir, lock));
        // A workspace member is covered by the lockfile above it.
        if has(dir, "package.json") && (top || own_lock || !has(root, "package.json")) {
            let manager = package_manager(dir);
            let args: Option<&[&str]> = match (kind, manager.as_str()) {
                (TaskKind::Install, "pnpm") => Some(&["install", "--no-frozen-lockfile"]),
                (TaskKind::Install, _) => Some(&["install"]),
                (TaskKind::Audit, "npm") if own_lock => Some(&["audit", "--json"]),
                (TaskKind::Audit, "npm") => {
                    skip("package.json", "no lockfile");
                    None
                }
                // A pnpm project can declare packages that pnpm itself loads.
                (TaskKind::Audit | TaskKind::Outdated, "pnpm") if has_config_dependencies(dir) => {
                    skip("package.json", "declares pnpm configDependencies");
                    None
                }
                (TaskKind::Audit, "pnpm") => Some(&["audit", "--json", NO_PNPMFILE]),
                (TaskKind::Outdated, "npm") => Some(&["outdated", "--json"]),
                (TaskKind::Outdated, "pnpm") if has(dir, "pnpm-workspace.yaml") => {
                    Some(&["-r", "outdated", "--format", "json", NO_PNPMFILE])
                }
                (TaskKind::Outdated, "pnpm") => {
                    Some(&["outdated", "--format", "json", NO_PNPMFILE])
                }
                _ => {
                    skip("package.json", &format!("{manager} is not supported"));
                    None
                }
            };
            if let Some(args) = args {
                steps.push(step(root, dir, &manager, args));
            }
        }
        if has(dir, "composer.json") {
            // Plugins and scripts are project code, and reading needs neither.
            let args: Option<&[&str]> = match kind {
                TaskKind::Install => Some(&["install", "--no-interaction"]),
                TaskKind::Audit if has(dir, "composer.lock") => Some(&[
                    "audit",
                    "--locked",
                    "--format=json",
                    "--no-interaction",
                    "--no-plugins",
                    "--no-scripts",
                ]),
                TaskKind::Outdated if has(dir, "composer.lock") => Some(&[
                    "outdated",
                    "--locked",
                    "--direct",
                    "--format=json",
                    "--no-interaction",
                    "--no-plugins",
                    "--no-scripts",
                ]),
                _ => {
                    skip("composer.json", "no lockfile");
                    None
                }
            };
            if let Some(args) = args {
                steps.push(step(root, dir, "composer", args));
            }
        }
        if has(dir, "Cargo.toml") {
            // A workspace member shares the lockfile above it.
            if has(dir, "Cargo.lock") {
                match kind {
                    TaskKind::Install => steps.push(step(root, dir, "cargo", &["fetch"])),
                    TaskKind::Audit if env::find_on_path("cargo-audit").is_none() => {
                        skip("Cargo.toml", "cargo-audit is not installed");
                    }
                    TaskKind::Audit => {
                        let lock = dir.join("Cargo.lock");
                        steps.push(outside(
                            root,
                            dir,
                            "cargo",
                            &["audit", "--json"],
                            "--file",
                            &lock,
                        ));
                    }
                    TaskKind::Outdated => {
                        let manifest = dir.join("Cargo.toml");
                        steps.push(outside(
                            root,
                            dir,
                            "cargo",
                            &["update", "--dry-run"],
                            "--manifest-path",
                            &manifest,
                        ));
                    }
                    _ => {}
                }
            } else if top || !has(root, "Cargo.lock") {
                skip("Cargo.toml", "no lockfile");
            }
        }
        if has(dir, "pubspec.yaml") {
            let args: Option<&[&str]> = match kind {
                TaskKind::Install => Some(&["pub", "get"]),
                TaskKind::Outdated => Some(&["pub", "outdated", "--json"]),
                _ => {
                    skip("pubspec.yaml", "Dart has no audit");
                    None
                }
            };
            if let Some(args) = args {
                steps.push(step(root, dir, "flutter", args));
            }
        }
    }
    (steps, skipped)
}

pub(super) fn git_steps(root: &Path, kind: TaskKind) -> Vec<Step> {
    let args: &[&str] = match kind {
        TaskKind::Fetch => &["fetch", "--prune"],
        TaskKind::Pull => &["pull", "--ff-only"],
        _ => &["push"],
    };
    vec![step(root, root, "git", args)]
}

/// `git gc` alone. Stale remote branches are pruned by fetching, and pruning here
/// could remove local branches where a remote is set up to mirror into them.
pub(super) fn tidy_steps(root: &Path) -> Vec<Step> {
    if Repository::containing(root).is_none() {
        return Vec::new();
    }
    vec![step(root, root, "git", &["gc"])]
}

/// What a task would run, so it can be shown before it does.
pub fn plan_task(root: &Path, kind: TaskKind) -> Result<Vec<Step>, CatalogError> {
    Ok(plan(&canonical_directory(root)?, kind).0)
}

pub(super) fn plan(root: &Path, kind: TaskKind) -> (Vec<Step>, Vec<String>) {
    match kind {
        TaskKind::Fetch | TaskKind::Pull | TaskKind::Push => (git_steps(root, kind), Vec::new()),
        TaskKind::Tidy => (tidy_steps(root), Vec::new()),
        TaskKind::Create => (Vec::new(), Vec::new()),
        _ => dependency_steps(root, kind),
    }
}
