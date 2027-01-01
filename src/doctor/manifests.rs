//! The project files Doctor reads once and shares between checks.

use super::*;

pub(super) struct Manifests {
    pub(super) package: Option<serde_json::Value>,
    pub(super) package_present: bool,
    pub(super) cargo_present: bool,
    pub(super) cargo_valid: bool,
    pub(super) composer_present: bool,
    pub(super) composer_valid: bool,
    pub(super) python: bool,
}

impl Manifests {
    pub(super) fn read(root: &Path) -> Self {
        let package = crate::read_json(&root.join("package.json"));
        let cargo = safe_manifest_text(&root.join("Cargo.toml"));
        Self {
            package_present: is_regular_file(&root.join("package.json")),
            package,
            cargo_present: is_regular_file(&root.join("Cargo.toml")),
            cargo_valid: cargo.as_deref().is_some_and(parse_cargo_manifest),
            composer_present: is_regular_file(&root.join("composer.json")),
            composer_valid: crate::read_json(&root.join("composer.json")).is_some(),
            python: ["pyproject.toml", "requirements.txt", "Pipfile"]
                .iter()
                .any(|name| is_regular_file(&root.join(name))),
        }
    }

    pub(super) fn malformed(&self) -> bool {
        (self.package_present && self.package.is_none())
            || (self.cargo_present && !self.cargo_valid)
            || (self.composer_present && !self.composer_valid)
    }
}
