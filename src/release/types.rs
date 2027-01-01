//! What a release report holds.

use super::*;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ReleaseTemplate {
    pub path: String,
    pub content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ReleaseFinding {
    pub id: String,
    pub label: String,
    /// One of `missing`, `present`, `invalid`, or `not-checked`. For
    /// `potential-secrets`, `present` means the check passed and `invalid`
    /// means secret-like values were found.
    pub state: String,
    pub summary: String,
    pub evidence: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ReleaseReadinessReport {
    pub project_root: String,
    pub project_name: String,
    pub overall_state: String,
    pub findings: Vec<ReleaseFinding>,
    pub templates: Vec<ReleaseTemplate>,
    pub report_text: String,
}

impl ReleaseReadinessReport {
    pub fn finding(&self, id: &str) -> Option<&ReleaseFinding> {
        self.findings.iter().find(|finding| finding.id == id)
    }
}

pub(super) fn finding(
    id: &str,
    label: &str,
    state: &str,
    summary: impl Into<String>,
    evidence: Vec<String>,
) -> ReleaseFinding {
    ReleaseFinding {
        id: id.into(),
        label: label.into(),
        state: state.into(),
        summary: summary.into(),
        evidence,
    }
}
