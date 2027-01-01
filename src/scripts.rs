//! Commands a project declares. Detection only: nothing here runs anything.

use crate::detect;
use crate::supervise::blocked_service_action;
use crate::{is_regular_file, read_json, safe_manifest_text};
use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};

const MAX_SCRIPTS: usize = 100;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Script {
    pub id: String,
    pub name: String,
    pub source: String,
    pub executable: String,
    pub args: Vec<String>,
    pub cwd: String,
    pub env_refs: Vec<String>,
}

/// The JavaScript package manager: declared, else implied by a lockfile.
pub(crate) fn package_manager(directory: &Path) -> String {
    let declared = read_json(&directory.join("package.json"))
        .and_then(|value| value.get("packageManager")?.as_str().map(str::to_string))
        .and_then(|value| value.split('@').next().map(str::to_string))
        .filter(|name| matches!(name.as_str(), "npm" | "pnpm" | "yarn" | "bun"));
    if let Some(manager) = declared {
        return manager;
    }
    // Workspace members share the lockfile of a parent directory.
    for directory in directory.ancestors().take(3) {
        for (lockfile, manager) in [
            ("pnpm-lock.yaml", "pnpm"),
            ("yarn.lock", "yarn"),
            ("bun.lock", "bun"),
            ("bun.lockb", "bun"),
            ("package-lock.json", "npm"),
        ] {
            if is_regular_file(&directory.join(lockfile)) {
                return manager.to_string();
            }
        }
    }
    "npm".to_string()
}

pub(crate) fn package_scripts(directory: &Path) -> Vec<(String, String)> {
    read_json(&directory.join("package.json"))
        .as_ref()
        .and_then(|value| value.get("scripts"))
        .and_then(serde_json::Value::as_object)
        .map(|scripts| {
            scripts
                .iter()
                .map(|(name, body)| (name.clone(), body.as_str().unwrap_or_default().to_string()))
                .collect()
        })
        .unwrap_or_default()
}

/// What `cargo run` needs to be told for each program of a package: nothing when
/// there is one, or when the package names the one it means. `None` when this is
/// not a Cargo project.
pub(crate) fn cargo_programs(root: &Path) -> Option<Vec<Option<String>>> {
    let manifest = safe_manifest_text(&root.join("Cargo.toml"))?;
    if !detect::parse_cargo_manifest(&manifest) {
        return None;
    }
    let manifest: toml::Value = toml::from_str(&manifest).ok()?;
    let name_of = |table: &toml::Value| Some(table.get("name")?.as_str()?.to_string());
    let package = manifest.get("package");
    // The programs Cargo finds by itself, with the file each is in.
    let mut found = Vec::new();
    let finds = package.and_then(|package| package.get("autobins"));
    if finds.and_then(toml::Value::as_bool) != Some(false) {
        found.extend(
            package
                .and_then(name_of)
                .map(|name| (name, PathBuf::from("src/main.rs"))),
        );
        let inside = std::fs::read_dir(root.join("src/bin"));
        for entry in inside.into_iter().flatten().flatten() {
            let file = Path::new("src/bin").join(entry.file_name());
            let Some(name) = file.file_stem().map(|n| n.to_string_lossy().into_owned()) else {
                continue;
            };
            if file.extension().is_some_and(|ending| ending == "rs") {
                found.push((name, file));
            } else {
                found.push((name, file.join("main.rs")));
            }
        }
    }
    let declared = manifest.get("bin").and_then(toml::Value::as_array);
    let declared: Vec<&toml::Value> = declared.into_iter().flatten().collect();
    // One of those files can be declared under another name.
    let files: Vec<PathBuf> = declared
        .iter()
        .filter_map(|bin| bin.get("path")?.as_str())
        .map(|path| {
            Path::new(path)
                .components()
                .filter(|c| *c != Component::CurDir)
                .collect()
        })
        .collect();
    found.retain(|(_, file)| !files.contains(file) && is_regular_file(&root.join(file)));
    let mut programs: Vec<String> = declared.into_iter().filter_map(name_of).collect();
    programs.splice(0..0, found.into_iter().map(|(name, _)| name));
    let mut seen = std::collections::HashSet::new();
    programs.retain(|name| seen.insert(name.clone()));
    let chosen = package.is_some_and(|package| package.get("default-run").is_some());
    Some(if programs.len() > 1 && !chosen {
        programs.into_iter().map(Some).collect()
    } else {
        programs.truncate(1);
        programs.into_iter().map(|_| None).collect()
    })
}

/// The project's own Python, which has its packages, or the one on the PATH.
pub(crate) fn python(root: &Path) -> String {
    let program = if cfg!(windows) {
        "Scripts/python.exe"
    } else {
        "bin/python"
    };
    [".venv", "venv"]
        .into_iter()
        .map(|name| root.join(name))
        .filter(|folder| is_regular_file(&folder.join("pyvenv.cfg")))
        .find_map(|folder| crate::env::runnable(&folder.join(program)))
        .map_or_else(
            || crate::env::PYTHON.to_string(),
            |path| path.to_string_lossy().into_owned(),
        )
}

struct Scripts {
    found: Vec<Script>,
}

impl Scripts {
    fn add(&mut self, source: &str, name: &str, cwd: &Path, executable: &str, args: &[&str]) {
        let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
        // Refused at launch anyway, so do not offer it. A name beginning with
        // '-' would be read as an option.
        if self.found.len() >= MAX_SCRIPTS
            || name.starts_with('-')
            || name.chars().any(char::is_control)
            || blocked_service_action(executable, &args).is_some()
        {
            return;
        }
        let id = format!("{source}:{name}");
        if self.found.iter().any(|script| script.id == id) {
            return;
        }
        self.found.push(Script {
            id,
            name: name.to_string(),
            source: source.to_string(),
            executable: executable.to_string(),
            args,
            cwd: cwd.to_string_lossy().into_owned(),
            env_refs: Vec::new(),
        });
    }
}

pub(crate) fn javascript_directories(root: &Path) -> Vec<PathBuf> {
    detect::nested_projects(root)
        .into_iter()
        .filter(|directory| is_regular_file(&directory.join("package.json")))
        .collect()
}

pub(crate) fn list(root: &Path) -> Vec<Script> {
    let mut scripts = Scripts { found: Vec::new() };
    let has = |name: &str| is_regular_file(&root.join(name));

    // Read once: a project can declare thousands of scripts.
    let manager = package_manager(root);
    for (name, _) in package_scripts(root) {
        scripts.add("package.json", &name, root, &manager, &["run", &name]);
    }
    if let Some(composer) = read_json(&root.join("composer.json")) {
        if let Some(declared) = composer
            .get("scripts")
            .and_then(serde_json::Value::as_object)
        {
            for name in declared
                .keys()
                .filter(|name| !name.starts_with("pre-") && !name.starts_with("post-"))
            {
                scripts.add(
                    "composer.json",
                    name,
                    root,
                    "composer",
                    // Composer otherwise stops a script after five minutes.
                    &["run-script", "--timeout=0", name],
                );
            }
        }
    }
    if has("artisan") {
        for name in ["serve", "test", "queue:work", "schedule:work"] {
            scripts.add("artisan", name, root, "php", &["artisan", name]);
        }
    }
    if let Some(programs) = cargo_programs(root) {
        for program in &programs {
            match program {
                None => scripts.add("Cargo.toml", "run", root, "cargo", &["run"]),
                Some(name) => scripts.add(
                    "Cargo.toml",
                    &format!("run {name}"),
                    root,
                    "cargo",
                    &["run", "--bin", name],
                ),
            }
        }
        scripts.add("Cargo.toml", "test", root, "cargo", &["test"]);
        scripts.add("Cargo.toml", "build", root, "cargo", &["build"]);
    }
    if has("pubspec.yaml") {
        // Flutter names the desktop device after the system it is on. Without a
        // desktop project it picks the phone or emulator that is connected.
        let device = std::env::consts::OS;
        let run: &[&str] = if root.join(device).is_dir() {
            &["run", "-d", device]
        } else {
            &["run"]
        };
        scripts.add("pubspec.yaml", "run", root, "flutter", run);
        scripts.add("pubspec.yaml", "test", root, "flutter", &["test"]);
        if root.join("android").is_dir() {
            scripts.add(
                "pubspec.yaml",
                "build apk",
                root,
                "flutter",
                &["build", "apk"],
            );
        }
    }
    if has("go.mod") {
        if has("main.go") {
            scripts.add("go.mod", "run", root, "go", &["run", "."]);
        }
        scripts.add("go.mod", "test", root, "go", &["test", "./..."]);
    }
    if has("manage.py") {
        let python = python(root);
        for name in ["runserver", "test"] {
            scripts.add("manage.py", name, root, &python, &["manage.py", name]);
        }
    }
    if has("gradlew") {
        for name in ["build", "test"] {
            scripts.add("gradlew", name, root, "./gradlew", &[name]);
        }
        if has("app/src/main/AndroidManifest.xml") {
            let name = "assembleDebug";
            scripts.add("gradlew", name, root, "./gradlew", &[name]);
        }
    }
    if let Some(makefile) = safe_manifest_text(&root.join("Makefile")) {
        for line in makefile.lines() {
            let Some((target, rest)) = line.split_once(':') else {
                continue;
            };
            let plain = !target.is_empty()
                && !rest.starts_with('=')
                && target
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'));
            if plain {
                scripts.add("Makefile", target, root, "make", &[target]);
            }
        }
    }
    if crate::COMPOSE_FILES.into_iter().any(has) {
        scripts.add("compose", "up", root, "docker", &["compose", "up"]);
    }
    for directory in javascript_directories(root) {
        let Ok(relative) = directory.strip_prefix(root) else {
            continue;
        };
        let source = format!("{}/package.json", relative.display());
        let manager = package_manager(&directory);
        for (name, _) in package_scripts(&directory) {
            scripts.add(&source, &name, &directory, &manager, &["run", &name]);
        }
    }
    distinct_names(scripts.found)
}

/// `composer test` and `artisan test` are both "test". The name is how a run is
/// shown and told apart, so a shared one also says where it comes from.
fn distinct_names(mut scripts: Vec<Script>) -> Vec<Script> {
    let mut count = std::collections::HashMap::<String, usize>::new();
    for script in &scripts {
        *count.entry(script.name.clone()).or_default() += 1;
    }
    for script in &mut scripts {
        if count[&script.name] > 1 {
            script.name = format!("{} ({})", script.name, script.source);
        }
    }
    scripts
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn scripts_that_share_a_name_say_where_they_come_from() {
        let root = std::env::temp_dir().join(crate::unique_id("same-names"));
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join("package.json"),
            r#"{"scripts":{"test":"vitest","dev":"vite"}}"#,
        )
        .unwrap();
        fs::write(
            root.join("composer.json"),
            r#"{"scripts":{"test":"phpunit"}}"#,
        )
        .unwrap();
        let mut names: Vec<String> = list(&root).into_iter().map(|script| script.name).collect();
        names.sort();
        assert_eq!(
            names,
            ["dev", "test (composer.json)", "test (package.json)"]
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn what_is_offered_can_run() {
        let root = std::env::temp_dir().join(crate::unique_id("runnable"));
        let write = |name: &str, content: &str| {
            let path = root.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        };
        let args = |id: &str| -> Option<Vec<String>> {
            let found = list(&root).into_iter().find(|script| script.id == id)?;
            Some(found.args)
        };
        // Cargo refuses a plain `run` when it has to choose.
        write("Cargo.toml", "[package]\nname = \"shop\"\n");
        write("src/main.rs", "");
        assert_eq!(args("Cargo.toml:run").unwrap(), ["run"]);
        write("src/bin/import.rs", "");
        assert_eq!(args("Cargo.toml:run"), None);
        assert_eq!(
            args("Cargo.toml:run import").unwrap(),
            ["run", "--bin", "import"]
        );
        assert!(args("Cargo.toml:run shop").is_some());
        write(
            "Cargo.toml",
            "[package]\nname = \"shop\"\ndefault-run = \"shop\"\n",
        );
        assert_eq!(args("Cargo.toml:run").unwrap(), ["run"]);

        // A file declared under a name of its own goes by that name only, and
        // one that is not there is not a program.
        let declared = "[package]\nname = \"shop\"\n[[bin]]\nname = \"loader\"\npath = \"./src/bin/import.rs\"\n";
        write("Cargo.toml", declared);
        assert!(args("Cargo.toml:run loader").is_some());
        assert_eq!(args("Cargo.toml:run import"), None);
        write(
            "Cargo.toml",
            &declared.replace("[[bin]]", "autobins = false\n[[bin]]"),
        );
        assert_eq!(args("Cargo.toml:run").unwrap(), ["run"]);
        fs::remove_file(root.join("src/main.rs")).unwrap();
        fs::remove_file(root.join("src/bin/import.rs")).unwrap();
        write(
            "Cargo.toml",
            "[package]\nname = \"shop\"\n[[bin]]\npath = \"src/main.rs\"\n",
        );
        assert_eq!(args("Cargo.toml:run"), None);

        // Only a desktop project can run as a desktop app.
        write("pubspec.yaml", "name: app\n");
        fs::create_dir(root.join("android")).unwrap();
        assert_eq!(args("pubspec.yaml:run").unwrap(), ["run"]);
        fs::create_dir(root.join(std::env::consts::OS)).unwrap();
        assert_eq!(
            args("pubspec.yaml:run").unwrap(),
            ["run", "-d", std::env::consts::OS]
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn risky_scripts_are_not_offered() {
        let root = std::env::temp_dir().join(crate::unique_id("scripts"));
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join("package.json"),
            r#"{"scripts":{"dev":"vite","deploy":"rsync","db:reset":"x"}}"#,
        )
        .unwrap();
        let ids: Vec<_> = list(&root).into_iter().map(|script| script.id).collect();
        assert!(ids.contains(&"package.json:dev".to_string()));
        assert!(!ids.iter().any(|id| id.ends_with(":deploy")));
        fs::remove_dir_all(root).unwrap();
    }
}
