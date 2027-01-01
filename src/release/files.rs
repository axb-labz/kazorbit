//! Checks on the documents and example files a release needs.

use super::*;

/// A root document whose name, without extension or suffix such as
/// `LICENSE-MIT`, is one of `stems`, in any letter case.
pub(super) fn find_document(directory: &Path, stems: &[&str]) -> Option<PathBuf> {
    let mut found: Vec<PathBuf> = fs::read_dir(directory)
        .ok()?
        .flatten()
        .filter(|entry| {
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            let stem = name.split(['.', '-']).next().unwrap_or_default();
            stems.contains(&stem)
        })
        .map(|entry| entry.path())
        .collect();
    found.sort();
    found.into_iter().next()
}

pub(super) fn relative_name(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .into_owned()
}

pub(super) fn file_finding(
    id: &str,
    label: &str,
    root: &Path,
    path: Option<&Path>,
    present: &str,
    missing: &str,
) -> ReleaseFinding {
    let Some(path) = path else {
        return finding(id, label, "missing", missing, Vec::new());
    };
    let name = relative_name(root, path);
    if !is_regular_file(path) {
        return finding(
            id,
            label,
            "invalid",
            format!("{name} is a link or a folder, not a file."),
            Vec::new(),
        );
    }
    match safe_manifest_text(path) {
        Some(text) if !text.trim().is_empty() => finding(id, label, "present", present, vec![name]),
        Some(_) => finding(
            id,
            label,
            "invalid",
            format!("{name} is empty."),
            Vec::new(),
        ),
        None => finding(
            id,
            label,
            "invalid",
            format!("{name} is too large or not text, so it was not read."),
            Vec::new(),
        ),
    }
}

pub(super) fn contributing_finding(
    root: &Path,
    readme: Option<&Path>,
    hidden: &[PathBuf],
) -> ReleaseFinding {
    let folders = [".github", "docs"]
        .into_iter()
        .filter(|folder| readable(root, folder, hidden))
        .map(|folder| root.join(folder));
    let guide = std::iter::once(root.to_path_buf())
        .chain(folders)
        .find_map(|directory| find_document(&directory, &["contributing"]));
    if guide.is_some() {
        return file_finding(
            "contributing",
            "Contribution guidance",
            root,
            guide.as_deref(),
            "A contributing guide was found.",
            "Add a contributing guide: how to run the checks and send a change.",
        );
    }
    let in_readme = readme.and_then(safe_manifest_text).is_some_and(|text| {
        text.lines().any(|line| {
            let line = line.trim_start();
            line.starts_with('#') && line.to_ascii_lowercase().contains("contribut")
        })
    });
    if in_readme {
        finding(
            "contributing",
            "Contribution guidance",
            "present",
            "The README has a section on contributing.",
            Vec::new(),
        )
    } else {
        finding(
            "contributing",
            "Contribution guidance",
            "missing",
            "No contributing guide. Add one if you want others to send changes.",
            Vec::new(),
        )
    }
}

pub(super) fn example_environment(paths: &[PathBuf]) -> (ReleaseFinding, Vec<String>) {
    if paths.is_empty() {
        return (
            finding(
                "example-env",
                "Example environment",
                "missing",
                "The project uses an environment file but has no example of it.",
                vec!["Checked .env.example, .env.sample, and .env.template.".into()],
            ),
            Vec::new(),
        );
    }
    let mut names = BTreeSet::new();
    let mut secrets = Vec::new();
    let mut invalid = false;
    for path in paths {
        let Some(text) = safe_manifest_text(path) else {
            invalid = true;
            continue;
        };
        let file = path
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or("template");
        for (number, line) in text.lines().enumerate() {
            let line = line.trim();
            let line = line.strip_prefix("export ").unwrap_or(line);
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((name, value)) = line.split_once('=') else {
                invalid = true;
                continue;
            };
            let name = name.trim();
            if !valid_env_name(name) {
                invalid = true;
                continue;
            }
            names.insert(name.to_string());
            if names_a_secret(name) && !placeholder_value(value) {
                secrets.push(format!("{file}:{}: {name}=<redacted>", number + 1));
            }
        }
    }
    let (state, summary) = if invalid {
        (
            "invalid",
            "The example environment file has lines that could not be read.",
        )
    } else {
        (
            "present",
            "An example environment file is in place. Only the names are read.",
        )
    };
    (
        finding(
            "example-env",
            "Example environment",
            state,
            summary,
            vec![format!("Names found: {}", names.len())],
        ),
        secrets,
    )
}

pub(super) fn secret_finding(no_templates: bool, secrets: Vec<String>) -> ReleaseFinding {
    let (state, summary, evidence) = if no_templates {
        (
            "not-checked",
            "No example environment file to check.",
            Vec::new(),
        )
    } else if secrets.is_empty() {
        (
            "present",
            "Nothing that looks like a secret. Real .env files are not read.",
            Vec::new(),
        )
    } else {
        (
            "invalid",
            "These look like real secrets. Remove them, and change any that were committed.",
            secrets,
        )
    };
    finding(
        "potential-secrets",
        "Secrets in example files",
        state,
        summary,
        evidence,
    )
}

pub(super) fn placeholder_value(value: &str) -> bool {
    // An unquoted value ends where a comment begins.
    let value = if value.trim_start().starts_with(['\'', '"']) {
        value
    } else {
        value.split(" #").next().unwrap_or_default()
    };
    let value = value.trim().trim_matches(['\'', '"']).to_ascii_lowercase();
    // `TOKEN_LIFETIME=60` and `SECURE_COOKIE=false` are settings.
    let setting = matches!(
        value.as_str(),
        "true" | "false" | "yes" | "no" | "on" | "off"
    ) || (value.len() <= 5 && value.chars().all(|c| c.is_ascii_digit()));
    value.is_empty()
        || setting
        || crate::security::stand_in(&value)
        || value == "null"
        || value.starts_with('<')
        || value.starts_with("${")
        || [
            "replace",
            "change-me",
            "changeme",
            "your",
            "example",
            "dummy",
            "xxx",
        ]
        .iter()
        .any(|marker| value.contains(marker))
}
