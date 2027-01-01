//! Checks on scripts, continuous integration and the declared version.

use super::*;

pub(super) struct Manifests {
    pub(super) package_text: Option<String>,
    pub(super) package: Option<serde_json::Value>,
    pub(super) cargo_text: Option<String>,
    pub(super) cargo: Option<toml::Value>,
    pub(super) composer: Option<serde_json::Value>,
}

impl Manifests {
    pub(super) fn read(root: &Path) -> Self {
        let package_text = safe_manifest_text(&root.join("package.json"));
        let cargo_text = safe_manifest_text(&root.join("Cargo.toml"));
        Self {
            package: package_text
                .as_deref()
                .and_then(|text| serde_json::from_str(text).ok()),
            cargo: cargo_text
                .as_deref()
                .and_then(|text| toml::from_str(text).ok()),
            composer: crate::read_json(&root.join("composer.json")),
            package_text,
            cargo_text,
        }
    }

    pub(super) fn malformed(&self) -> bool {
        (self.package_text.is_some() && self.package.is_none())
            || (self.cargo_text.is_some() && self.cargo.is_none())
    }
}

pub(super) fn scripts_finding(root: &Path, manifests: &Manifests) -> ReleaseFinding {
    let result = |state, summary: &str, evidence: String| {
        finding("scripts", "Scripts", state, summary, vec![evidence])
    };
    if manifests.package_text.is_some() && manifests.package.is_none() {
        return result(
            "invalid",
            "package.json could not be read, so its scripts are unknown.",
            "package.json".into(),
        );
    }
    let count = |value: &Option<serde_json::Value>| {
        value
            .as_ref()
            .and_then(|value| value.get("scripts"))
            .and_then(serde_json::Value::as_object)
            .map_or(0, serde_json::Map::len)
    };
    for (name, scripts) in [
        ("package.json", count(&manifests.package)),
        ("composer.json", count(&manifests.composer)),
    ] {
        if scripts > 0 {
            return result(
                "present",
                "The project declares commands to run.",
                format!("{name} scripts: {scripts}"),
            );
        }
    }
    if manifests
        .cargo_text
        .as_deref()
        .is_some_and(parse_cargo_manifest)
    {
        return result(
            "present",
            "Cargo provides the usual commands.",
            "Cargo.toml".into(),
        );
    }
    if let Some(name) = [
        "pubspec.yaml",
        "go.mod",
        "Makefile",
        "gradlew",
        "manage.py",
        "artisan",
    ]
    .into_iter()
    .find(|name| is_regular_file(&root.join(name)))
    {
        return result(
            "present",
            "The project's tools provide the usual commands.",
            format!("{name} found"),
        );
    }
    if manifests.package_text.is_some() || manifests.cargo_text.is_some() {
        return result(
            "missing",
            "No scripts or commands were found.",
            "Checked package.json and Cargo.toml.".into(),
        );
    }
    result(
        "not-checked",
        "No project file that lists commands was found.",
        "Checked package.json, Cargo.toml and similar files.".into(),
    )
}

pub(super) fn ci_finding(root: &Path, hidden: &[PathBuf]) -> ReleaseFinding {
    let workflows = root.join(".github/workflows");
    let has_workflow = readable(root, ".github/workflows", hidden)
        && fs::read_dir(&workflows).is_ok_and(|entries| {
            entries.flatten().any(|entry| {
                entry
                    .path()
                    .extension()
                    .is_some_and(|ext| ext == "yml" || ext == "yaml")
            })
        });
    let found = if has_workflow {
        Some(".github/workflows")
    } else {
        [
            ".gitlab-ci.yml",
            ".circleci/config.yml",
            "azure-pipelines.yml",
        ]
        .into_iter()
        .find(|name| readable(root, name, hidden) && is_regular_file(&root.join(name)))
    };
    match found {
        Some(path) => finding(
            "ci",
            "CI configuration",
            "present",
            "A CI setup was found.",
            vec![path.to_string()],
        ),
        None => finding(
            "ci",
            "CI configuration",
            "missing",
            "No CI setup. Add one so changes are checked automatically.",
            vec![
                "Checked GitHub Actions, GitLab CI, CircleCI, and Azure Pipelines markers.".into(),
            ],
        ),
    }
}

pub(super) fn toml_string<'a>(value: &'a toml::Value, path: &[&str]) -> Option<&'a str> {
    path.iter()
        .try_fold(value, |value, key| value.get(key))?
        .as_str()
}

pub(super) fn declared_version(
    root: &Path,
    manifests: &Manifests,
    hidden: &[PathBuf],
) -> Option<String> {
    let json = |value: &Option<serde_json::Value>| {
        value.as_ref()?.get("version")?.as_str().map(str::to_string)
    };
    let cargo = || {
        let cargo = manifests.cargo.as_ref()?;
        toml_string(cargo, &["package", "version"])
            .or_else(|| toml_string(cargo, &["workspace", "package", "version"]))
            .map(str::to_string)
    };
    let pyproject = || {
        let value: toml::Value =
            toml::from_str(&safe_manifest_text(&root.join("pyproject.toml"))?).ok()?;
        toml_string(&value, &["project", "version"])
            .or_else(|| toml_string(&value, &["tool", "poetry", "version"]))
            .map(str::to_string)
    };
    let pubspec = || {
        safe_manifest_text(&root.join("pubspec.yaml"))?
            .lines()
            .find_map(|line| line.strip_prefix("version:"))
            .map(|value| value.trim().to_string())
    };
    let gradle = || {
        [
            "app/build.gradle",
            "app/build.gradle.kts",
            "build.gradle",
            "build.gradle.kts",
        ]
        .iter()
        .filter(|name| readable(root, name, hidden))
        .filter_map(|name| safe_manifest_text(&root.join(name)))
        .find_map(|text| {
            text.lines().find_map(|line| {
                let rest = line.trim().strip_prefix("versionName")?;
                let value = rest.trim_start_matches([' ', '=']).trim_matches('"');
                Some(value.to_string())
            })
        })
    };
    json(&manifests.package)
        .or_else(cargo)
        .or_else(|| json(&manifests.composer))
        .or_else(pyproject)
        .or_else(pubspec)
        .or_else(gradle)
        .filter(|version| !version.trim().is_empty())
        .map(|version| version.chars().take(64).collect())
}

pub(super) fn version_finding(
    root: &Path,
    manifests: &Manifests,
    hidden: &[PathBuf],
) -> ReleaseFinding {
    let result = |state, summary: &str, evidence: String| {
        finding(
            "version",
            "Version metadata",
            state,
            summary,
            vec![evidence],
        )
    };
    if manifests.malformed() {
        return result(
            "invalid",
            "A project file could not be read, so the version is unknown.",
            "Checked package.json and Cargo.toml.".into(),
        );
    }
    if let Some(version) = declared_version(root, manifests, hidden) {
        return result(
            "present",
            "A version is declared.",
            format!("Version {version}"),
        );
    }
    if manifests.package_text.is_some() || manifests.cargo_text.is_some() {
        result(
            "missing",
            "No version is declared.",
            "Checked package.json and Cargo.toml version fields.".into(),
        )
    } else {
        result(
            "not-checked",
            "No project file with a version was found.",
            "Checked package.json, Cargo.toml and similar files.".into(),
        )
    }
}
