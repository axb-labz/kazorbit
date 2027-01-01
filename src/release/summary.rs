//! The overall state and the report as text.

use super::*;

/// Nothing is there yet, or only an empty file.
pub(crate) fn can_start(path: &Path) -> bool {
    match fs::symlink_metadata(path) {
        Ok(found) => {
            found.is_file() && safe_manifest_text(path).is_some_and(|text| text.trim().is_empty())
        }
        Err(error) => error.kind() == std::io::ErrorKind::NotFound,
    }
}

pub(super) fn overall_state(findings: &[ReleaseFinding]) -> String {
    let any = |state: &str| findings.iter().any(|finding| finding.state == state);
    let unchecked = findings
        .iter()
        .any(|finding| finding.state == "not-checked" && finding.id != "potential-secrets");
    if any("invalid") {
        "blocked"
    } else if any("missing") {
        "attention"
    } else if unchecked {
        "not-checked"
    } else {
        "ready-for-owner-review"
    }
    .into()
}

pub(super) fn report_text(
    root: &Path,
    project_name: &str,
    overall: &str,
    findings: &[ReleaseFinding],
) -> String {
    let mut report = format!(
        "Release-readiness report\nProject: {project_name}\nRoot: {}\nOverall: {overall}\n\n",
        root.display()
    );
    report.push_str("This is an advisory, read-only scan. It does not choose a license, rotate secrets, publish files, or certify that secrets are absent.\n\n");
    for finding in findings {
        report.push_str(&format!(
            "[{}] {} — {}\n",
            finding.state.to_ascii_uppercase(),
            finding.label,
            finding.summary
        ));
        for item in &finding.evidence {
            report.push_str(&format!("  - {item}\n"));
        }
    }
    report
}
