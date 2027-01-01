use super::*;

fn fixture(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(crate::unique_id(name));
    fs::create_dir_all(&root).unwrap();
    root
}

fn write_complete(root: &Path, environment: &str) {
    fs::create_dir_all(root.join(".github/workflows")).unwrap();
    fs::write(
        root.join("README.md"),
        "# Example\n\n## Contributing\nOpen a PR.\n",
    )
    .unwrap();
    fs::write(root.join("LICENSE"), "Copyright Example\n").unwrap();
    fs::write(root.join("CONTRIBUTING.md"), "# Contributing\n").unwrap();
    fs::write(root.join(".gitignore"), "target/\n.env\n").unwrap();
    fs::write(root.join(".env.example"), environment).unwrap();
    fs::write(root.join(".github/workflows/ci.yml"), "name: CI\n").unwrap();
    fs::write(
        root.join("package.json"),
        r#"{"version":"1.2.3","scripts":{"test":"node test.js","build":"vite build"}}"#,
    )
    .unwrap();
}

#[test]
fn a_clean_complete_project_is_ready_and_a_leaked_secret_blocks_it() {
    let root = fixture("release-ready");
    write_complete(&root, "APP_PORT=3000\nAPI_KEY=\n");
    let report = inspect_release_readiness(&root).unwrap();
    assert!(report.findings.iter().all(|f| f.state == "present"));
    assert_eq!(report.overall_state, "ready-for-owner-review");
    assert!(report.templates.is_empty());

    fs::write(root.join(".env.example"), "API_KEY=actual-value\n").unwrap();
    let report = inspect_release_readiness(&root).unwrap();
    assert_eq!(
        report.finding("potential-secrets").unwrap().state,
        "invalid"
    );
    assert_eq!(report.overall_state, "blocked");
    assert!(!report.report_text.contains("actual-value"));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn ordinary_example_values_are_not_called_secrets() {
    for (value, placeholder) in [
        ("postgres", true),
        ("60", true),
        ("false", true),
        (" # openssl rand", true),
        ("\"change-me\"", true),
        ("Zq8vT2mLx", false),
        ("\"Zq8 #T2mLx\"", false),
        ("83920174", false),
    ] {
        assert_eq!(placeholder_value(value), placeholder, "{value}");
    }
}

#[test]
fn dual_licenses_and_workspace_versions_are_recognised() {
    let root = fixture("release-rust");
    fs::write(
        root.join("Cargo.toml"),
        "[workspace]\nmembers=[]\n[workspace.package]\nversion=\"1.0.0\"\n",
    )
    .unwrap();
    fs::write(root.join("LICENSE-MIT"), "MIT\n").unwrap();
    fs::write(root.join("readme.md"), "# x\n").unwrap();
    let report = inspect_release_readiness(&root).unwrap();
    for id in ["license", "version", "readme", "scripts"] {
        assert_eq!(report.finding(id).unwrap().state, "present", "{id}");
    }
    assert!(report.finding("example-env").is_none());
    assert!(!report.templates.iter().any(|t| t.path == "LICENSE"));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn invalid_missing_and_redacted_advisories_are_distinct() {
    let root = fixture("release-boundaries");
    fs::write(root.join("README.md"), "\n").unwrap();
    fs::create_dir(root.join(".gitignore")).unwrap();
    fs::write(
        root.join(".env.example"),
        "SERVICE_SECRET=actual-value\nBAD LINE\n",
    )
    .unwrap();
    fs::write(root.join("package.json"), "{not json").unwrap();
    let report = inspect_release_readiness(&root).unwrap();
    for (id, state) in [
        ("readme", "invalid"),
        ("license", "missing"),
        ("contributing", "missing"),
        ("ignore-rules", "invalid"),
        ("example-env", "invalid"),
        ("scripts", "invalid"),
        ("version", "invalid"),
        ("ci", "missing"),
        ("potential-secrets", "invalid"),
    ] {
        assert_eq!(report.finding(id).unwrap().state, state, "{id}");
    }
    assert!(!report.report_text.contains("actual-value"));
    assert!(report.templates.iter().any(|t| t.path == "README.md"));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn release_diff_is_preview_only_and_rejects_traversal() {
    let root = fixture("release-diff");
    fs::write(root.join("README.md"), "old line\n").unwrap();
    let diff = preview_release_diff(&root, "README.md", "new line\n").unwrap();
    for expected in [
        "--- a/README.md",
        "+++ b/README.md",
        "-old line",
        "+new line",
    ] {
        assert!(diff.contains(expected));
    }
    assert_eq!(
        fs::read_to_string(root.join("README.md")).unwrap(),
        "old line\n"
    );
    let error = preview_release_diff(&root, "../outside.txt", "unsafe").unwrap_err();
    assert!(error.to_string().contains("template path"));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn nothing_in_a_hidden_folder_reaches_the_report() {
    let root = std::env::temp_dir().join(format!("kazorbit-release-hidden-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("app")).unwrap();
    fs::write(root.join("app/build.gradle"), "versionName \"9.9.9\"\n").unwrap();
    let root = crate::platform::canonicalize(&root).unwrap();

    let all = inspect_release_readiness(&root).unwrap();
    assert!(all.report_text.contains("9.9.9"), "{}", all.report_text);
    let some = inspect_release_readiness_without(&root, &[root.join("app")]).unwrap();
    assert!(!some.report_text.contains("9.9.9"), "{}", some.report_text);
    fs::remove_dir_all(root).unwrap();
}
