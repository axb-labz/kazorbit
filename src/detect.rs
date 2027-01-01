//! Manifest-based project detection. Reads bounded files only; runs nothing.

use crate::{is_regular_file, read_json, safe_manifest_text, CatalogError, DEFAULT_EXCLUSIONS};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

const SKIPPED_LIMIT: usize = 500;

#[derive(Debug, Default)]
pub(crate) struct Detection {
    pub stacks: Vec<String>,
    pub evidence: Vec<String>,
}

impl Detection {
    fn add(&mut self, stack: &str, evidence: impl Into<String>) {
        self.add_stack(stack);
        self.evidence.push(evidence.into());
    }

    fn add_stack(&mut self, stack: &str) {
        if !self.stacks.iter().any(|existing| existing == stack) {
            self.stacks.push(stack.to_string());
        }
    }
}

pub(crate) fn has_git_marker(path: &Path) -> bool {
    fs::symlink_metadata(path.join(".git"))
        .map(|metadata| !metadata.file_type().is_symlink())
        .unwrap_or(false)
}

pub(crate) fn parse_cargo_manifest(text: &str) -> bool {
    toml::from_str::<toml::Value>(text)
        .ok()
        .and_then(|value| value.as_table().cloned())
        .is_some_and(|table| table.contains_key("package") || table.contains_key("workspace"))
}

fn detect_javascript(path: &Path, detection: &mut Detection) {
    if !is_regular_file(&path.join("package.json")) {
        return;
    }
    let Some(value) = read_json(&path.join("package.json")) else {
        detection.add("JavaScript", "package.json (malformed or unreadable)");
        return;
    };
    let mut found = false;
    for field in ["dependencies", "devDependencies", "peerDependencies"] {
        let Some(dependencies) = value.get(field).and_then(serde_json::Value::as_object) else {
            continue;
        };
        for dependency in dependencies.keys() {
            let stack = match dependency.as_str() {
                "react" | "react-dom" => "React",
                "next" => "Next.js",
                "vite" => "Vite",
                "vue" => "Vue",
                "svelte" => "Svelte",
                "@angular/core" => "Angular",
                "typescript" => "TypeScript",
                "@tauri-apps/api" | "@tauri-apps/cli" => "Tauri",
                "electron" => "Electron",
                _ => continue,
            };
            detection.add(stack, format!("package.json → {dependency}"));
            found = true;
        }
    }
    if found {
        detection.add_stack("JavaScript");
    } else {
        detection.add("JavaScript", "package.json");
    }
    if value.get("workspaces").is_some() {
        detection.add("Monorepo", "workspace: package.json");
    }
}

pub(crate) fn detect(path: &Path) -> Option<Detection> {
    let mut detection = Detection::default();
    let has = |name: &str| is_regular_file(&path.join(name));

    detect_javascript(path, &mut detection);
    if has("Cargo.toml") {
        match safe_manifest_text(&path.join("Cargo.toml")) {
            Some(text) if parse_cargo_manifest(&text) => {
                detection.add("Rust", "Cargo.toml");
                if text.contains("[workspace]") {
                    detection.add("Monorepo", "workspace: Cargo.toml");
                }
            }
            _ => detection.add("Rust", "Cargo.toml (malformed or unreadable)"),
        }
    }
    if let Some(name) = ["pyproject.toml", "requirements.txt", "Pipfile"]
        .into_iter()
        .find(|name| has(name))
    {
        detection.add("Python", name);
        if has("manage.py") {
            detection.add("Django", "Django marker: manage.py");
        }
    }
    if has("pubspec.yaml") {
        detection.add("Flutter/Dart", "pubspec.yaml");
    }
    if has("composer.json") {
        match read_json(&path.join("composer.json")) {
            Some(value) => {
                let laravel = ["require", "require-dev"].iter().any(|field| {
                    value
                        .get(field)
                        .and_then(serde_json::Value::as_object)
                        .is_some_and(|dependencies| dependencies.contains_key("laravel/framework"))
                });
                detection.add("PHP", "composer.json");
                if laravel {
                    detection.add("Laravel", "composer.json → laravel/framework");
                }
            }
            None => detection.add("PHP", "composer.json (malformed or unreadable)"),
        }
    }
    if has("artisan") {
        detection.add("Laravel", "Laravel marker: artisan");
    }
    for marker in ["bootstrap/app.php", "config/app.php"] {
        if has(marker) {
            detection.add("Laravel", format!("Laravel marker: {marker}"));
        }
    }
    if has("go.mod") {
        detection.add("Go", "go.mod");
    }
    if has("go.work") {
        detection.add("Monorepo", "workspace: go.work");
    }
    let gradle_files = [
        "build.gradle",
        "build.gradle.kts",
        "settings.gradle",
        "settings.gradle.kts",
    ];
    if let Some(name) = gradle_files.into_iter().find(|name| has(name)) {
        let android = has("app/src/main/AndroidManifest.xml")
            || has("src/main/AndroidManifest.xml")
            || gradle_files.into_iter().any(|file| {
                safe_manifest_text(&path.join(file))
                    .is_some_and(|text| text.contains("com.android"))
            });
        detection.add(if android { "Android" } else { "Gradle" }, name);
    }
    if has("pom.xml") {
        detection.add("Java", "pom.xml");
    }
    if has("Gemfile") {
        detection.add("Ruby", "Gemfile");
    }
    if let Some(name) = dotnet_marker(path) {
        detection.add(".NET", name);
    }
    if has("tsconfig.json") {
        detection.add("TypeScript", "tsconfig.json");
    }
    if has("src-tauri/tauri.conf.json") || has("tauri.conf.json") {
        detection.add("Tauri", "tauri.conf.json");
    }
    for (name, manager) in [
        ("package-lock.json", "npm"),
        ("pnpm-lock.yaml", "pnpm"),
        ("yarn.lock", "Yarn"),
        ("bun.lock", "Bun"),
        ("bun.lockb", "Bun"),
    ] {
        if has(name) {
            detection.add("JavaScript", format!("lockfile: {name} ({manager})"));
        }
    }
    for name in ["pnpm-workspace.yaml", "lerna.json", "turbo.json"] {
        if has(name) {
            detection.add("Monorepo", format!("workspace: {name}"));
        }
    }
    if let Some(name) = crate::COMPOSE_FILES.into_iter().find(|name| has(name)) {
        detection.add("Docker Compose", name);
    }

    for (file, tool) in [
        (".ddev/config.yaml", "DDEV"),
        (".lando.yml", "Lando"),
        ("supabase/config.toml", "Supabase"),
    ] {
        if has(file) {
            detection.add(tool, file);
        }
    }

    if detection.stacks.is_empty() && detection.evidence.is_empty() && !has_git_marker(path) {
        return None;
    }
    Some(detection)
}

fn dotnet_marker(path: &Path) -> Option<String> {
    fs::read_dir(path)
        .ok()?
        .flatten()
        .take(500)
        .filter_map(|entry| entry.file_name().into_string().ok())
        .find(|name| name.ends_with(".csproj") || name.ends_with(".sln"))
}

pub(crate) struct Walk<'a> {
    pub max_depth: usize,
    pub exclusions: HashSet<String>,
    pub cancel: &'a AtomicBool,
    pub candidates: Vec<PathBuf>,
    pub skipped: Vec<String>,
}

impl Walk<'_> {
    fn skip(&mut self, message: String) {
        if self.skipped.len() < SKIPPED_LIMIT {
            self.skipped.push(message);
        }
    }

    /// Collect project directories below `root`. Once inside a project, only
    /// nested repositories are reported; its other sub-packages are components.
    pub(crate) fn run(&mut self, root: &Path) -> Result<(), CatalogError> {
        // The selected root must be readable; anything below it may be skipped.
        fs::read_dir(root)?;
        self.visit(root, 0, false);
        Ok(())
    }

    fn visit(&mut self, directory: &Path, depth: usize, inside_project: bool) {
        if self.cancel.load(Ordering::Relaxed) {
            return;
        }
        let is_project = detect(directory).is_some();
        if is_project && (!inside_project || has_git_marker(directory)) {
            self.candidates.push(directory.to_path_buf());
        }
        if depth >= self.max_depth {
            return;
        }
        // The chosen root often holds a stray manifest; it must not hide
        // everything below it.
        let inside_project = inside_project || (is_project && depth > 0);
        let entries =
            fs::read_dir(directory).and_then(|entries| entries.collect::<Result<Vec<_>, _>>());
        let mut entries = match entries {
            Ok(entries) => entries,
            Err(error) => {
                self.skip(format!("unreadable: {} ({error})", directory.display()));
                return;
            }
        };
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let Ok(file_type) = entry.file_type() else {
                self.skip(format!("unreadable: {}", entry.path().display()));
                continue;
            };
            if file_type.is_symlink() {
                if entry.path().is_dir() {
                    self.skip(format!("symlink skipped: {}", entry.path().display()));
                }
                continue;
            }
            if !file_type.is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if self.exclusions.contains(&name) {
                self.skip(format!("excluded: {}", entry.path().display()));
                continue;
            }
            if name.starts_with('.') {
                self.skip(format!("hidden folder skipped: {}", entry.path().display()));
                continue;
            }
            self.visit(&entry.path(), depth + 1, inside_project);
        }
    }
}

/// Sub-directories that may be components of a project.
pub(crate) fn component_directories(root: &Path) -> Vec<PathBuf> {
    fn collect(directory: &Path, depth: usize, found: &mut Vec<PathBuf>) {
        if depth >= 2 || found.len() >= 2_000 {
            return;
        }
        let Ok(entries) = fs::read_dir(directory) else {
            return;
        };
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.')
                || DEFAULT_EXCLUSIONS.contains(&name.as_str())
                || matches!(name.as_str(), "test" | "tests" | "fixtures" | "examples")
            {
                continue;
            }
            found.push(entry.path());
            collect(&entry.path(), depth + 1, found);
        }
    }
    let mut found = Vec::new();
    collect(root, 0, &mut found);
    found
}

/// Component directories with a manifest of their own.
pub(crate) fn nested_projects(root: &Path) -> Vec<PathBuf> {
    component_directories(root)
        .into_iter()
        .filter(|path| detect(path).is_some_and(|detection| !detection.stacks.is_empty()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(crate::unique_id(name));
        fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn malformed_manifest_still_has_explicit_low_confidence_evidence() {
        let root = fixture("malformed");
        fs::write(root.join("package.json"), "{not json").unwrap();
        let detection = detect(&root).unwrap();
        assert_eq!(detection.stacks, vec!["JavaScript"]);
        assert!(detection.evidence[0].contains("malformed"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn android_go_and_dotnet_projects_are_recognised() {
        let root = fixture("stacks");
        fs::write(root.join("go.mod"), "module x\n").unwrap();
        fs::write(root.join("app.csproj"), "<Project/>\n").unwrap();
        fs::write(
            root.join("build.gradle.kts"),
            "plugins { id(\"com.android.application\") }",
        )
        .unwrap();
        let stacks = detect(&root).unwrap().stacks;
        for expected in ["Go", ".NET", "Android"] {
            assert!(stacks.iter().any(|stack| stack == expected), "{stacks:?}");
        }
        fs::remove_dir_all(root).unwrap();
    }
}
