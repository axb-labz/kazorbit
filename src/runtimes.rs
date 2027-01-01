//! Which language and SDK versions a project asks for, beside the ones
//! installed. Files are read; nothing of the project's is run.

use crate::detect;
use crate::doctor::installed_version;
use crate::redact::redact_line;
use crate::{canonical_directory, env, CatalogError};
use serde::Serialize;
use std::collections::HashMap;
use std::path::Path;

mod range;
mod sources;
use range::satisfies;
use sources::{requirements, Wanted};

const MAX_FOLDERS: usize = 40;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct RuntimeCheck {
    pub tool: String,
    pub wanted: String,
    /// The file it came from, relative to the project.
    pub source: String,
    pub installed: Option<String>,
    /// `ok`, `mismatch`, `missing` or `unknown`.
    pub state: String,
}

/// `Missing`, or installed with a version that may not be readable.
#[derive(Clone)]
enum Found {
    Missing,
    Installed(Option<String>),
}

/// Flutter and its Dart update themselves when run, so their versions are read
/// from the SDK's own files instead.
fn sdk_version(tool: &str) -> Found {
    let Some(program) = env::find_on_path(tool) else {
        return Found::Missing;
    };
    let program = crate::platform::canonicalize(&program).unwrap_or(program);
    let Some(sdk) = program.parent().and_then(Path::parent) else {
        return Found::Installed(None);
    };
    let first_line = |file: &str| {
        crate::safe_manifest_text(&sdk.join(file))
            .and_then(|text| text.lines().next().map(|line| line.trim().to_string()))
    };
    let version = if tool == "flutter" {
        crate::read_json(&sdk.join("bin/cache/flutter.version.json"))
            .and_then(|value| value.get("frameworkVersion")?.as_str().map(str::to_string))
            .or_else(|| first_line("version"))
    } else {
        first_line("bin/cache/dart-sdk/version").or_else(|| first_line("version"))
    };
    Found::Installed(version)
}

fn probe(tool: &str) -> Found {
    let program = match tool {
        "Node" => "node",
        "PHP" => "php",
        "Rust" => "rustc",
        "Python" => env::PYTHON,
        "Go" => "go",
        "Ruby" => "ruby",
        "Bun" => "bun",
        "Deno" => "deno",
        "Flutter" => return sdk_version("flutter"),
        "Dart" => return sdk_version("dart"),
        _ => return Found::Missing,
    };
    let mut answer = installed_version(program);
    if answer.is_none() && program == "python3" {
        answer = installed_version("python");
    }
    answer.map_or(Found::Missing, Found::Installed)
}

fn judge(wanted: &Wanted, found: &Found) -> (Option<String>, &'static str) {
    match found {
        Found::Missing => (None, "missing"),
        Found::Installed(version) => {
            let state = match version
                .as_deref()
                .and_then(|version| satisfies(&wanted.range, wanted.dialect, version))
            {
                Some(true) => "ok",
                Some(false) => "mismatch",
                None => "unknown",
            };
            (version.clone(), state)
        }
    }
}

pub fn runtime_checks(root: &Path) -> Result<Vec<RuntimeCheck>, CatalogError> {
    let root = canonical_directory(root)?;
    let mut folders = vec![root.clone()];
    folders.extend(detect::nested_projects(&root));
    folders.truncate(MAX_FOLDERS);
    let mut probed: HashMap<&'static str, Found> = HashMap::new();
    let mut checks = Vec::new();
    for folder in folders {
        let prefix = folder
            .strip_prefix(&root)
            .ok()
            .map(|relative| {
                relative
                    .components()
                    .map(|part| format!("{}/", part.as_os_str().to_string_lossy()))
                    .collect::<String>()
            })
            .unwrap_or_default();
        for wanted in requirements(&folder) {
            let found = probed
                .entry(wanted.tool)
                .or_insert_with(|| probe(wanted.tool));
            let (installed, state) = judge(&wanted, found);
            checks.push(RuntimeCheck {
                tool: wanted.tool.to_string(),
                wanted: redact_line(&wanted.range.chars().take(300).collect::<String>())
                    .chars()
                    .take(80)
                    .collect(),
                source: format!("{prefix}{}", wanted.source),
                installed,
                state: state.to_string(),
            });
        }
    }
    Ok(checks)
}

#[cfg(test)]
mod tests {
    use super::*;
    use range::Dialect;

    #[test]
    fn nothing_unreadable_is_ever_called_ok() {
        let wanted = |range: &str| Wanted {
            tool: "Node",
            range: range.into(),
            source: ".nvmrc",
            dialect: Dialect::Pinned,
        };
        let have = Found::Installed(Some("20.1.0".into()));
        assert_eq!(judge(&wanted("20"), &have).1, "ok");
        assert_eq!(judge(&wanted("18"), &have).1, "mismatch");
        assert_eq!(judge(&wanted("lts/*"), &have).1, "unknown");
        assert_eq!(judge(&wanted("20"), &Found::Installed(None)).1, "unknown");
        assert_eq!(judge(&wanted("lts/*"), &Found::Missing).1, "missing");
    }
}
