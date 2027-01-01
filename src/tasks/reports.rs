//! Reading what each package tool prints.

use super::*;

pub(super) fn summary(kind: TaskKind, packages: &[Package]) -> String {
    match kind {
        TaskKind::Audit if packages.is_empty() => "No known vulnerabilities".to_string(),
        TaskKind::Audit => format!(
            "{} with advisories",
            plural(packages.len() as u64, "package")
        ),
        TaskKind::Outdated if packages.is_empty() => "No updates reported".to_string(),
        TaskKind::Outdated => format!("{} with updates", plural(packages.len() as u64, "package")),
        TaskKind::Create => "Created".to_string(),
        _ => "Finished".to_string(),
    }
}

pub(super) fn text(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(redact_line)
}

/// Whether a report can be taken at its word. These tools exit with an error
/// when they find something, so an error that found nothing is a failed check,
/// never a clean one.
pub(super) fn believable(program: &str, kind: TaskKind, code: Option<i32>, found: usize) -> bool {
    match (program, kind) {
        _ if code == Some(0) => true,
        ("cargo", TaskKind::Outdated) => false,
        // Warnings alone can end it with an error; the report is still whole.
        ("cargo", TaskKind::Audit) => true,
        // Composer also exits with 2 for abandoned packages alone.
        ("composer", TaskKind::Audit) if code == Some(2) => true,
        _ => found > 0,
    }
}

/// The JSON document in output that may have other lines around it.
pub(super) fn document(report: &str) -> Option<Value> {
    // A warning above the report may itself hold braces.
    let mut offset = 0;
    let start = report
        .split_inclusive('\n')
        .find_map(|line| {
            let at = offset;
            offset += line.len();
            let text = line.trim_start();
            text.starts_with(['{', '['])
                .then(|| at + line.len() - text.len())
        })
        .or_else(|| report.find(['{', '[']))?;
    serde_json::Deserializer::from_str(&report[start..])
        .into_iter::<Value>()
        .next()?
        .ok()
}

/// `None` when there is no usable report, as when the registry was unreachable.
pub(super) fn read_report(
    program: &str,
    kind: TaskKind,
    report: &str,
    folder: &str,
) -> Option<Vec<Package>> {
    let package = |name: &str| Package {
        folder: folder.to_string(),
        name: redact_line(name),
        ..Package::default()
    };
    if program == "cargo" && kind == TaskKind::Outdated {
        // "    Updating serde v1.0.1 -> v1.0.2"
        return Some(
            report
                .lines()
                .filter_map(|line| {
                    let mut words = line.trim().strip_prefix("Updating ")?.split_whitespace();
                    let name = words.next()?;
                    let current = words.next()?.strip_prefix('v')?;
                    let latest = words.nth(1)?.strip_prefix('v')?;
                    Some(Package {
                        current: Some(current.into()),
                        latest: Some(latest.into()),
                        ..package(name)
                    })
                })
                .collect(),
        );
    }
    // Both print nothing at all when there is nothing to say.
    if report.trim().is_empty() {
        return (kind == TaskKind::Outdated && matches!(program, "npm" | "pnpm")).then(Vec::new);
    }
    let report = document(report)?;
    if report.get("error").is_some() {
        return None;
    }
    let object = |key: &str| report.get(key).and_then(Value::as_object);
    let mut found = Vec::new();
    match (program, kind) {
        ("npm", TaskKind::Audit) => {
            for (name, value) in object("vulnerabilities")? {
                let title = value
                    .get("via")
                    .and_then(Value::as_array)
                    .and_then(|via| via.iter().find_map(|entry| text(entry.get("title"))));
                let fix = match value.get("fixAvailable") {
                    Some(Value::Bool(false)) | None => "No fix yet".to_string(),
                    Some(Value::Object(fix)) => text(fix.get("version"))
                        .zip(text(fix.get("name")))
                        .map_or("A fix is available".into(), |(v, n)| {
                            format!("Fixed by {n} {v}")
                        }),
                    Some(_) => "A fix is available".to_string(),
                };
                found.push(Package {
                    severity: text(value.get("severity")),
                    current: text(value.get("range")),
                    note: Some(title.map_or(fix.clone(), |t| format!("{t}. {fix}"))),
                    ..package(name)
                });
            }
        }
        ("pnpm", TaskKind::Audit) => {
            for value in object("advisories")?.values() {
                found.push(Package {
                    severity: text(value.get("severity")),
                    current: text(value.get("vulnerable_versions")),
                    latest: text(value.get("patched_versions")),
                    note: text(value.get("title")),
                    ..package(&text(value.get("module_name"))?)
                });
            }
        }
        ("composer", TaskKind::Audit) => {
            // An empty list is written as an array.
            let advisories = report.get("advisories")?;
            for (name, list) in advisories.as_object().into_iter().flatten() {
                // Keyed by number rather than listed, in some versions.
                let first = list
                    .as_array()
                    .and_then(|l| l.first())
                    .or_else(|| list.as_object().and_then(|l| l.values().next()));
                found.push(Package {
                    severity: text(first.and_then(|f| f.get("severity"))),
                    current: text(first.and_then(|f| f.get("affectedVersions"))),
                    note: text(first.and_then(|f| f.get("title"))),
                    ..package(name)
                });
            }
        }
        ("cargo", TaskKind::Audit) => {
            let list = report.get("vulnerabilities")?.get("list")?.as_array()?;
            for value in list {
                let crate_ = value.get("package")?;
                found.push(Package {
                    current: text(crate_.get("version")),
                    note: text(value.get("advisory").and_then(|a| a.get("title"))),
                    ..package(&text(crate_.get("name"))?)
                });
            }
        }
        ("npm" | "pnpm", TaskKind::Outdated) => {
            for (name, value) in report.as_object()? {
                // One per workspace that declares it.
                let value = value.as_array().and_then(|a| a.first()).unwrap_or(value);
                found.push(Package {
                    current: text(value.get("current")),
                    latest: text(value.get("latest")),
                    note: value
                        .get("current")
                        .is_none()
                        .then(|| "Not installed".into()),
                    ..package(name)
                });
            }
        }
        ("composer", TaskKind::Outdated) => {
            let list = report.get("locked").or_else(|| report.get("installed"))?;
            for value in list.as_array()? {
                let (current, latest) = (text(value.get("version")), text(value.get("latest")));
                if current != latest {
                    found.push(Package {
                        current,
                        latest,
                        note: text(value.get("warning")),
                        ..package(&text(value.get("name"))?)
                    });
                }
            }
        }
        ("flutter", TaskKind::Outdated) => {
            for value in report.get("packages")?.as_array()? {
                let version = |key: &str| text(value.get(key).and_then(|v| v.get("version")));
                let (current, latest) = (version("current"), version("latest"));
                if current.is_some() && current != latest {
                    found.push(Package {
                        current,
                        latest,
                        ..package(&text(value.get("package"))?)
                    });
                }
            }
        }
        _ => return None,
    }
    Some(if kind == TaskKind::Audit {
        one_per_package(found)
    } else {
        found
    })
}

pub(super) fn weight(severity: Option<&str>) -> u8 {
    match severity {
        Some("critical") => 4,
        Some("high") => 3,
        Some("moderate" | "medium") => 2,
        Some("low") => 1,
        _ => 0,
    }
}

/// The worst advisory of each package, saying how many more there are.
pub(super) fn one_per_package(found: Vec<Package>) -> Vec<Package> {
    let mut packages: Vec<(Package, usize)> = Vec::new();
    for package in found {
        match packages.iter_mut().find(|(p, _)| p.name == package.name) {
            Some((kept, count)) => {
                *count += 1;
                if weight(package.severity.as_deref()) > weight(kept.severity.as_deref()) {
                    *kept = package;
                }
            }
            None => packages.push((package, 1)),
        }
    }
    packages.sort_by_key(|(p, _)| std::cmp::Reverse(weight(p.severity.as_deref())));
    packages
        .into_iter()
        .map(|(mut package, count)| {
            if count > 1 {
                let note = package.note.unwrap_or_default();
                package.note = Some(format!("{note} (and {} more)", count - 1));
            }
            package
        })
        .collect()
}
