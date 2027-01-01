fn fixture(name: &str) -> std::path::PathBuf {
    let root = std::env::temp_dir().join(format!(
        "kazorbit-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&root).unwrap();
    // The temporary folder is a link on macOS, and the catalog stores real paths.
    kazorbit_core::canonicalize(&root).unwrap()
}

/// A one-service profile, as the app saves it.
fn save_profile(
    catalog: &mut kazorbit_core::Catalog,
    project_id: &str,
    profile_id: Option<&str>,
    name: &str,
    command: &[&str],
    cwd: &std::path::Path,
    env_refs: &[&str],
) -> Result<kazorbit_core::ServiceProfile, kazorbit_core::CatalogError> {
    let service = kazorbit_core::ServiceSpec {
        id: "main".into(),
        executable: command[0].into(),
        args: command[1..].iter().map(|arg| (*arg).into()).collect(),
        cwd: cwd.to_string_lossy().into_owned(),
        env_refs: env_refs.iter().map(|name| (*name).into()).collect(),
        ..Default::default()
    };
    catalog.save_service_profile(project_id, profile_id, name, &[service])
}

#[test]
fn adding_a_folder_creates_a_stable_catalog_entry_without_touching_source_files() {
    let temp_root = fixture("red-test");
    let project_root = temp_root.join("Demo Project");
    std::fs::create_dir_all(&project_root).unwrap();
    std::fs::write(project_root.join("package.json"), r#"{"name":"demo"}"#).unwrap();
    let source_before = std::fs::read(project_root.join("package.json")).unwrap();

    let db_path = temp_root.join("catalog.sqlite");
    let mut catalog = kazorbit_core::Catalog::open(&db_path).unwrap();
    let first = catalog.add_folder(&project_root).unwrap();
    let second = catalog.add_folder(&project_root).unwrap();

    assert_eq!(first.id, second.id);
    assert_eq!(first.name, "Demo Project");
    assert!(first.stacks.iter().any(|stack| stack == "JavaScript"));
    assert_eq!(
        std::fs::read(project_root.join("package.json")).unwrap(),
        source_before
    );

    let _ = std::fs::remove_dir_all(temp_root);
}

#[test]
fn catalog_metadata_filters_sorting_and_manual_profiles_stay_local_and_explicit() {
    let temp_root = fixture("query-test");
    let alpha = temp_root.join("Alpha Project");
    let beta = temp_root.join("Beta Project");
    std::fs::create_dir_all(&alpha).unwrap();
    std::fs::create_dir_all(&beta).unwrap();
    std::fs::write(
        alpha.join("package.json"),
        r#"{"dependencies":{"react":"19"}}"#,
    )
    .unwrap();
    std::fs::write(beta.join("Cargo.toml"), "[package]\nname = \"beta\"\n").unwrap();

    let db_path = temp_root.join("catalog.sqlite");
    let mut catalog = kazorbit_core::Catalog::open(&db_path).unwrap();
    let alpha_entry = catalog.add_folder(&alpha).unwrap();
    let beta_entry = catalog.add_folder(&beta).unwrap();
    catalog
        .update_metadata(
            &alpha_entry.id,
            "Client Portal",
            &["client".into(), "web".into()],
        )
        .unwrap();
    catalog.set_lifecycle(&beta_entry.id, "paused").unwrap();
    save_profile(
        &mut catalog,
        &alpha_entry.id,
        None,
        "Develop",
        &["npm", "run", "dev"],
        &alpha,
        &["PORT"],
    )
    .unwrap();

    let filtered = catalog
        .list_projects(Some("client"), None, kazorbit_core::SortOrder::Name)
        .unwrap();
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered[0].name, "Client Portal");
    assert_eq!(
        catalog
            .list_projects(None, Some("paused"), kazorbit_core::SortOrder::Name)
            .unwrap()[0]
            .id,
        beta_entry.id
    );
    let detail = catalog.get_project(&alpha_entry.id).unwrap().unwrap();
    assert_eq!(detail.profiles[0].args, vec!["run", "dev"]);
    assert_eq!(detail.profiles[0].env_refs, vec!["PORT"]);

    let _ = std::fs::remove_dir_all(temp_root);
}

#[test]
fn editing_a_saved_profile_updates_the_same_record_and_persists_all_fields() {
    let temp_root = fixture("profile-edit");
    let project_root = temp_root.join("Profile Edit Project");
    std::fs::create_dir_all(&project_root).unwrap();
    let mut catalog = kazorbit_core::Catalog::open(&temp_root.join("catalog.sqlite")).unwrap();
    let project = catalog.add_folder(&project_root).unwrap();
    let original = save_profile(
        &mut catalog,
        &project.id,
        None,
        "Develop",
        &["npm", "run", "dev"],
        &project_root,
        &["PORT"],
    )
    .unwrap();
    let edited = save_profile(
        &mut catalog,
        &project.id,
        Some(&original.id),
        "Preview",
        &["cargo", "run", "--release"],
        &project_root,
        &["NODE_ENV"],
    )
    .unwrap();

    assert_eq!(edited.id, original.id);
    let detail = catalog.get_project(&project.id).unwrap().unwrap();
    assert_eq!(detail.profiles.len(), 1);
    assert_eq!(detail.profiles[0].name, "Preview");
    assert_eq!(detail.profiles[0].executable, "cargo");
    assert_eq!(detail.profiles[0].args, vec!["run", "--release"]);
    assert_eq!(detail.profiles[0].cwd, project_root.to_string_lossy());
    assert_eq!(detail.profiles[0].env_refs, vec!["NODE_ENV"]);

    let reopened = kazorbit_core::Catalog::open(&temp_root.join("catalog.sqlite"))
        .unwrap()
        .get_project(&project.id)
        .unwrap()
        .unwrap();
    assert_eq!(reopened.profiles, detail.profiles);
    // Windows cannot delete the catalog while it is open.
    let _ = std::fs::remove_dir_all(temp_root);
}

#[test]
fn cancellation_stops_a_bounded_scan_before_enumerating_selected_root() {
    use std::sync::atomic::AtomicBool;

    let temp_root = fixture("cancel");
    std::fs::create_dir_all(temp_root.join("nested")).unwrap();
    std::fs::write(temp_root.join("nested").join("package.json"), "{}").unwrap();
    let db_path = temp_root.join("catalog.sqlite");
    let mut catalog = kazorbit_core::Catalog::open(&db_path).unwrap();
    let cancel = AtomicBool::new(true);

    let report = catalog
        .scan_root_with_cancel(&temp_root, Some(4), &[], &cancel)
        .unwrap();

    assert!(report.canceled);
    assert!(report.projects.is_empty());
    assert!(report.skipped.iter().any(|entry| entry == "scan canceled"));
    assert!(temp_root.join("nested").join("package.json").exists());
    // Windows cannot delete the catalog while it is open.
    let _ = std::fs::remove_dir_all(temp_root);
}

#[test]
fn detection_covers_lockfiles_laravel_workspaces_and_nested_components() {
    let temp_root = fixture("detection-breadth");
    let project_root = temp_root.join("Workspace");
    let nested = project_root.join("apps").join("web");
    std::fs::create_dir_all(&nested).unwrap();
    std::fs::write(
        project_root.join("package.json"),
        r#"{"workspaces":["apps/*"],"dependencies":{"react":"19"}}"#,
    )
    .unwrap();
    std::fs::write(project_root.join("package-lock.json"), "{}").unwrap();
    std::fs::write(project_root.join("pnpm-lock.yaml"), "lockfileVersion: 9").unwrap();
    std::fs::write(
        project_root.join("composer.json"),
        r#"{"require":{"laravel/framework":"^11.0"}}"#,
    )
    .unwrap();
    std::fs::write(project_root.join("artisan"), "#!/usr/bin/env php").unwrap();
    std::fs::write(
        nested.join("package.json"),
        r#"{"dependencies":{"vite":"7"}}"#,
    )
    .unwrap();

    let mut catalog = kazorbit_core::Catalog::open(&temp_root.join("catalog.sqlite")).unwrap();
    let project = catalog.add_folder(&project_root).unwrap();
    assert!(project.stacks.iter().any(|stack| stack == "Monorepo"));
    assert!(project.stacks.iter().any(|stack| stack == "Laravel"));
    assert!(project
        .evidence
        .iter()
        .any(|evidence| evidence.contains("package-lock.json")));
    assert!(project
        .evidence
        .iter()
        .any(|evidence| evidence.contains("pnpm-lock.yaml")));
    assert!(project
        .evidence
        .iter()
        .any(|evidence| evidence.contains("laravel/framework")));
    let detail = catalog.get_project(&project.id).unwrap().unwrap();
    assert!(detail
        .components
        .iter()
        .any(|component| component.root == nested.to_string_lossy()));
    // Windows cannot delete the catalog while it is open.
    let _ = std::fs::remove_dir_all(temp_root);
}

#[test]
fn detection_is_bounded_for_malformed_permission_and_symlink_markers() {
    let temp_root = fixture("detection-negative");
    let malformed = temp_root.join("malformed");
    let symlinked = temp_root.join("symlinked");
    std::fs::create_dir_all(&malformed).unwrap();
    std::fs::create_dir_all(&symlinked).unwrap();
    std::fs::write(malformed.join("package.json"), [0xff, 0xfe]).unwrap();
    std::fs::write(malformed.join("yarn.lock"), "# bounded marker").unwrap();
    std::fs::write(symlinked.join("real-lock"), "not read").unwrap();
    #[cfg(unix)]
    {
        let permission = temp_root.join("permission");
        std::fs::create_dir_all(&permission).unwrap();
        std::fs::write(permission.join("package.json"), "{}").unwrap();
        let mut mode = std::fs::metadata(permission.join("package.json"))
            .unwrap()
            .permissions();
        use std::os::unix::fs::PermissionsExt;
        mode.set_mode(0o0);
        std::fs::set_permissions(permission.join("package.json"), mode).unwrap();
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(
        symlinked.join("real-lock"),
        symlinked.join("package-lock.json"),
    )
    .unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(symlinked.join("real-lock"), symlinked.join(".git")).unwrap();

    let mut catalog = kazorbit_core::Catalog::open(&temp_root.join("catalog.sqlite")).unwrap();
    let malformed_project = catalog.add_folder(&malformed).unwrap();
    assert!(malformed_project
        .evidence
        .iter()
        .any(|evidence| evidence.contains("malformed")));
    assert!(malformed_project
        .evidence
        .iter()
        .any(|evidence| evidence.contains("yarn.lock")));
    #[cfg(unix)]
    {
        let permission_project = catalog.add_folder(&temp_root.join("permission")).unwrap();
        assert!(permission_project
            .evidence
            .iter()
            .any(|evidence| evidence.contains("malformed or unreadable")));
    }
    #[cfg(unix)]
    {
        let symlinked_project = catalog.add_folder(&symlinked).unwrap();
        assert!(!symlinked_project
            .evidence
            .iter()
            .any(|evidence| evidence.contains("package-lock.json")));
        assert_eq!(symlinked_project.git.state, "unknown");
    }
    // Windows cannot delete the catalog while it is open.
    let _ = std::fs::remove_dir_all(temp_root);
}

#[test]
fn git_status_is_bounded_read_only_and_reports_known_or_unknown_state() {
    let temp_root = fixture("git-status");
    let git_root = temp_root.join("git-root");
    let nonrepo = temp_root.join("nonrepo");
    let failed = temp_root.join("failed-git");
    std::fs::create_dir_all(&git_root).unwrap();
    std::fs::create_dir_all(&nonrepo).unwrap();
    std::fs::create_dir_all(&failed).unwrap();
    std::fs::write(git_root.join("package.json"), "{}").unwrap();
    std::fs::write(nonrepo.join("package.json"), "{}").unwrap();
    std::fs::write(failed.join("package.json"), "{}").unwrap();
    std::fs::write(failed.join(".git"), "not a git directory").unwrap();
    let run = |args: &[&str]| {
        let output = std::process::Command::new("git")
            .args(args)
            .current_dir(&git_root)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .output()
            .unwrap();
        assert!(output.status.success(), "git {:?}: {:?}", args, output);
    };
    run(&["init", "-q"]);
    run(&["config", "user.email", "kazorbit@example.invalid"]);
    run(&["config", "user.name", "Kazorbit Fixture"]);
    run(&["add", "package.json"]);
    run(&["commit", "-qm", "fixture"]);

    let mut catalog = kazorbit_core::Catalog::open(&temp_root.join("catalog.sqlite")).unwrap();
    let clean = catalog.add_folder(&git_root).unwrap();
    assert_eq!(clean.git.state, "known");
    assert!(clean.git.branch.is_some());
    assert_eq!(clean.git.dirty, Some(false));
    std::fs::write(git_root.join("package.json"), "{\"changed\":true}").unwrap();
    let dirty = catalog.add_folder(&git_root).unwrap();
    assert_eq!(dirty.git.dirty, Some(true));
    std::fs::write(git_root.join("untracked.txt"), "untracked").unwrap();
    let untracked_dirty = catalog.add_folder(&git_root).unwrap();
    assert_eq!(untracked_dirty.git.dirty, Some(true));
    let nonrepo_project = catalog.add_folder(&nonrepo).unwrap();
    assert_eq!(nonrepo_project.git.state, "not-repository");
    let failed_project = catalog.add_folder(&failed).unwrap();
    assert_eq!(failed_project.git.state, "unknown");
    assert_eq!(failed_project.git.branch, None);
    assert_eq!(failed_project.git.dirty, None);
    // Windows cannot delete the catalog while it is open.
    let _ = std::fs::remove_dir_all(temp_root);
}

#[test]
fn collections_components_and_stack_corrections_persist_without_source_mutation() {
    let temp_root = fixture("domain");
    let project_root = temp_root.join("Monorepo");
    let component_root = project_root.join("apps").join("web app");
    std::fs::create_dir_all(&component_root).unwrap();
    std::fs::write(
        project_root.join("package.json"),
        r#"{"dependencies":{"react":"19"}}"#,
    )
    .unwrap();
    std::fs::write(
        component_root.join("package.json"),
        r#"{"dependencies":{"vite":"7"}}"#,
    )
    .unwrap();
    let db_path = temp_root.join("catalog.sqlite");
    let mut catalog = kazorbit_core::Catalog::open(&db_path).unwrap();
    let project = catalog.add_folder(&project_root).unwrap();

    catalog.correct_stack(&project.id, "React", false).unwrap();
    catalog.correct_stack(&project.id, "Svelte", true).unwrap();
    let rescanned = catalog.add_folder(&project_root).unwrap();
    assert!(!rescanned.stacks.iter().any(|stack| stack == "React"));
    assert!(rescanned.stacks.iter().any(|stack| stack == "Svelte"));
    let collection = catalog.create_collection("Client work").unwrap();
    catalog
        .add_project_to_collection(&collection.id, &project.id)
        .unwrap();
    let component = catalog
        .add_component(&project.id, "Web app", &component_root)
        .unwrap();

    let mut reopened = kazorbit_core::Catalog::open(&db_path).unwrap();
    let detail = reopened.get_project(&project.id).unwrap().unwrap();
    assert!(!detail.project.stacks.iter().any(|stack| stack == "React"));
    assert!(detail.project.stacks.iter().any(|stack| stack == "Svelte"));
    assert_eq!(detail.components[0].id, component.id);
    assert!(detail.components[0]
        .stacks
        .iter()
        .any(|stack| stack == "Vite"));
    assert_eq!(
        reopened.list_collections().unwrap()[0].project_ids,
        vec![project.id.clone()]
    );

    reopened.merge_component(&component.id).unwrap();
    assert!(reopened
        .get_project(&project.id)
        .unwrap()
        .unwrap()
        .components
        .is_empty());
    assert!(project_root.join("package.json").exists());
    // Windows cannot delete the catalog while it is open.
    let _ = std::fs::remove_dir_all(temp_root);
}

#[test]
fn profiles_canonicalize_cwd_retain_argument_spaces_and_reject_shell_or_secret_values() {
    let temp_root = fixture("profiles-safety");
    let project_root = temp_root.join("Project With Spaces");
    let nested = project_root.join("service dir");
    std::fs::create_dir_all(&nested).unwrap();
    std::fs::write(project_root.join("package.json"), "{}\n").unwrap();
    let mut catalog = kazorbit_core::Catalog::open(&temp_root.join("catalog.sqlite")).unwrap();
    let project = catalog.add_folder(&project_root).unwrap();

    let profile = save_profile(
        &mut catalog,
        &project.id,
        None,
        "Develop",
        &["node", "server.js", "--label=path with spaces"],
        &nested,
        &["PORT"],
    )
    .unwrap();
    let profile = profile.services[0].clone();
    assert_eq!(
        profile.cwd,
        kazorbit_core::canonicalize(&nested)
            .unwrap()
            .to_string_lossy()
    );
    assert_eq!(profile.args[1], "--label=path with spaces");
    assert_eq!(profile.env_refs, vec!["PORT"]);
    assert!(save_profile(
        &mut catalog,
        &project.id,
        None,
        "Unsafe",
        &["node;rm"],
        &nested,
        &["PORT=secret"]
    )
    .unwrap_err()
    .to_string()
    .contains("shell"));
    // Windows cannot delete the catalog while it is open.
    let _ = std::fs::remove_dir_all(temp_root);
}

fn single_service(
    executable: &str,
    args: &[&str],
    cwd: &std::path::Path,
) -> kazorbit_core::ServiceSpec {
    kazorbit_core::ServiceSpec {
        id: "main".into(),
        executable: executable.into(),
        args: args.iter().map(|arg| (*arg).into()).collect(),
        cwd: cwd.to_string_lossy().into_owned(),
        ..Default::default()
    }
}

#[cfg(unix)]
#[test]
fn service_manager_launches_one_owned_safe_process_and_stops_it_cleanly() {
    use kazorbit_core::{RunKind, RunState};

    let temp_root = fixture("service-manager");
    let project_root = temp_root.join("Safe Fixture");
    std::fs::create_dir_all(&project_root).unwrap();
    let mut catalog = kazorbit_core::Catalog::open(&temp_root.join("catalog.sqlite")).unwrap();
    let project = catalog.add_folder(&project_root).unwrap();
    let profile = catalog
        .save_service_profile(
            &project.id,
            None,
            "Develop",
            &[single_service("sleep", &["30"], &project_root)],
        )
        .unwrap();
    let manager = kazorbit_core::ServiceManager::default();
    let started = manager
        .launch(catalog.profile_request(&profile.id).unwrap())
        .unwrap();
    assert_eq!(started.state, RunState::Running);
    assert!(started.services[0].pid.is_some());
    assert!(manager
        .launch(catalog.profile_request(&profile.id).unwrap())
        .is_err());
    let stopped = manager
        .stop(&project.id, RunKind::Profile)
        .unwrap()
        .unwrap();
    assert_eq!(stopped.state, RunState::Stopped);
    assert!(stopped.services[0].pid.is_none());
    // Windows cannot delete the catalog while it is open.
    let _ = std::fs::remove_dir_all(temp_root);
}

#[test]
fn service_manager_rejects_missing_tools_and_forbidden_commands_without_spawning() {
    let temp_root = fixture("service-negative");
    let project_root = temp_root.join("Negative Fixture");
    std::fs::create_dir_all(&project_root).unwrap();
    let mut catalog = kazorbit_core::Catalog::open(&temp_root.join("catalog.sqlite")).unwrap();
    let project = catalog.add_folder(&project_root).unwrap();
    let missing = catalog
        .save_service_profile(
            &project.id,
            None,
            "Develop",
            &[single_service(
                "kazorbit-tool-that-is-not-installed",
                &[],
                &project_root,
            )],
        )
        .unwrap();
    let manager = kazorbit_core::ServiceManager::default();
    assert!(manager
        .launch(catalog.profile_request(&missing.id).unwrap())
        .unwrap_err()
        .to_string()
        .contains("not found"));
    let forbidden = single_service("npm", &["install"], &project_root);
    assert!(catalog
        .save_service_profile(&project.id, None, "Build", std::slice::from_ref(&forbidden))
        .unwrap_err()
        .to_string()
        .contains("not allowed"));
    // The supervisor refuses it too, however the request was built.
    let mut request = catalog.profile_request(&missing.id).unwrap();
    request.services = vec![forbidden];
    assert!(manager
        .launch(request)
        .unwrap_err()
        .to_string()
        .contains("not allowed"));
    assert!(manager.list_runs().is_empty());
    // Windows cannot delete the catalog while it is open.
    let _ = std::fs::remove_dir_all(temp_root);
}

#[test]
fn project_doctor_is_read_only_redacts_env_values_and_reports_manifest_evidence() {
    let temp_root = fixture("doctor-redaction");
    std::fs::write(
        temp_root.join("package.json"),
        r#"{"packageManager":"definitely-missing@1.0.0","dependencies":{"react":"19"},"scripts":{"dev":"vite --port 45678"}}"#,
    )
    .unwrap();
    std::fs::write(
        temp_root.join(".env.example"),
        "API_TOKEN=super-secret-value\nPORT=45678\n",
    )
    .unwrap();
    let before = std::fs::read_dir(&temp_root).unwrap().count();

    let report = kazorbit_core::inspect_project_doctor(&temp_root).unwrap();
    let encoded = serde_json::to_string(&report).unwrap();

    assert!(report
        .checks
        .iter()
        .any(|check| check.id == "tools" && check.state == "unknown"));
    assert!(report.required_env_names.contains(&"API_TOKEN".to_string()));
    assert!(report.required_env_names.contains(&"PORT".to_string()));
    assert!(!encoded.contains("super-secret-value"));
    assert!(report.checks.iter().any(
        |check| check.id == "ports" && check.evidence.iter().any(|item| item.contains("45678"))
    ));
    // Advice appears only beside checks that need doing something.
    assert!(report.checks.iter().all(
        |check| check.fix_preview.is_some() == matches!(check.state.as_str(), "warn" | "fail")
    ));
    assert_eq!(std::fs::read_dir(&temp_root).unwrap().count(), before);
    assert!(!temp_root.join("doctor-fix.log").exists());
    // Windows cannot delete the catalog while it is open.
    let _ = std::fs::remove_dir_all(temp_root);
}

#[test]
fn project_doctor_distinguishes_malformed_and_absent_manifests_without_false_positive_tools() {
    let temp_root = fixture("doctor-negative");
    std::fs::write(temp_root.join("package.json"), "{not json").unwrap();
    #[cfg(unix)]
    {
        std::fs::write(
            temp_root.join("private.env"),
            "PRIVATE_SECRET=do-not-report",
        )
        .unwrap();
        std::os::unix::fs::symlink(
            temp_root.join("private.env"),
            temp_root.join(".env.example"),
        )
        .unwrap();
    }
    let report = kazorbit_core::inspect_project_doctor(&temp_root).unwrap();
    let encoded = serde_json::to_string(&report).unwrap();

    assert!(!report
        .required_env_names
        .contains(&"PRIVATE_SECRET".to_string()));
    assert!(!encoded.contains("do-not-report"));
    assert!(report
        .checks
        .iter()
        .any(|check| check.id == "dependencies" && check.state == "unknown"));
    assert!(report
        .checks
        .iter()
        .any(|check| check.id == "tools" && check.state == "unknown"));
    assert!(report
        .checks
        .iter()
        .any(|check| check.id == "docker" && check.state == "skip"));
    assert!(!report.checks.iter().any(
        |check| check.id == "tools" && check.evidence.iter().any(|item| item.contains("cargo"))
    ));
    // Windows cannot delete the catalog while it is open.
    let _ = std::fs::remove_dir_all(temp_root);
}

#[test]
fn project_doctor_reports_successful_detached_git_status_with_detached_evidence() {
    let temp_root = fixture("doctor-detached-git");
    std::fs::write(temp_root.join("package.json"), "{}\n").unwrap();
    let run = |args: &[&str]| {
        let output = std::process::Command::new("git")
            .args(["-C", &temp_root.to_string_lossy()])
            .args(args)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .output()
            .unwrap();
        assert!(output.status.success(), "git {:?}: {:?}", args, output);
    };
    run(&["init", "-q"]);
    run(&["config", "user.email", "kazorbit@example.invalid"]);
    run(&["config", "user.name", "Kazorbit Fixture"]);
    run(&["add", "package.json"]);
    run(&["commit", "-qm", "fixture"]);
    run(&["checkout", "--detach", "-q", "HEAD"]);

    let report = kazorbit_core::inspect_project_doctor(&temp_root).unwrap();
    let git = report
        .checks
        .iter()
        .find(|check| check.id == "git")
        .unwrap();
    assert_eq!(git.state, "pass");
    assert!(git.evidence.iter().any(|item| item.contains("detached")));
    assert_eq!(git.summary, "Everything is committed.");
    // Windows cannot delete the catalog while it is open.
    let _ = std::fs::remove_dir_all(temp_root);
}

#[test]
fn project_doctor_rejects_syntactically_malformed_cargo_manifest() {
    let temp_root = fixture("doctor-malformed-cargo");
    std::fs::write(temp_root.join("Cargo.toml"), "[package]\nnot valid = =\n").unwrap();

    let report = kazorbit_core::inspect_project_doctor(&temp_root).unwrap();
    let tools = report
        .checks
        .iter()
        .find(|check| check.id == "tools")
        .unwrap();
    let dependencies = report
        .checks
        .iter()
        .find(|check| check.id == "dependencies")
        .unwrap();
    assert_eq!(tools.state, "unknown");
    assert_eq!(dependencies.state, "unknown");
    assert!(!tools
        .evidence
        .iter()
        .any(|item| item.contains("cargo: available")));
    assert!(!dependencies
        .evidence
        .iter()
        .any(|item| item.contains("Cargo.toml manifest detected")));
    // Windows cannot delete the catalog while it is open.
    let _ = std::fs::remove_dir_all(temp_root);
}

#[test]
fn project_doctor_does_not_default_package_manager_when_lockfiles_are_ambiguous() {
    let temp_root = fixture("doctor-ambiguous-manager");
    std::fs::write(
        temp_root.join("package.json"),
        r#"{"dependencies":{"react":"19"}}"#,
    )
    .unwrap();
    std::fs::write(temp_root.join("package-lock.json"), "{}").unwrap();
    std::fs::write(temp_root.join("pnpm-lock.yaml"), "lockfileVersion: 9\n").unwrap();

    let report = kazorbit_core::inspect_project_doctor(&temp_root).unwrap();
    let tools = report
        .checks
        .iter()
        .find(|check| check.id == "tools")
        .unwrap();
    let dependencies = report
        .checks
        .iter()
        .find(|check| check.id == "dependencies")
        .unwrap();
    assert_eq!(tools.state, "unknown");
    assert_eq!(dependencies.state, "unknown");
    assert!(!tools
        .evidence
        .iter()
        .any(|item| item.contains("npm: available")));
    assert!(tools.evidence.iter().any(|item| item.contains("ambiguous")));
    assert!(dependencies
        .evidence
        .iter()
        .any(|item| item.contains("ambiguous")));
    // Windows cannot delete the catalog while it is open.
    let _ = std::fs::remove_dir_all(temp_root);
}

#[cfg(unix)]
#[test]
fn project_doctor_does_not_spawn_an_unsupported_declared_package_manager() {
    use std::os::unix::fs::PermissionsExt;

    let temp_root = fixture("doctor-unsupported-manager");
    let bin = temp_root.join("bin");
    let marker = temp_root.join("spawned.marker");
    std::fs::create_dir_all(&bin).unwrap();
    let probe = bin.join("doctor-probe-tool");
    std::fs::write(
        &probe,
        format!("#!/bin/sh\nprintf spawned > {}\n", marker.display()),
    )
    .unwrap();
    let mut permissions = std::fs::metadata(&probe).unwrap().permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(&probe, permissions).unwrap();
    std::fs::write(
        temp_root.join("package.json"),
        r#"{"packageManager":"doctor-probe-tool@1.0.0","dependencies":{"react":"19"}}"#,
    )
    .unwrap();

    let previous_path = std::env::var_os("PATH");
    let mut path = std::ffi::OsString::from(&bin);
    if let Some(previous_path) = &previous_path {
        path.push(":");
        path.push(previous_path);
    }
    std::env::set_var("PATH", path);
    let report = kazorbit_core::inspect_project_doctor(&temp_root).unwrap();
    if let Some(previous_path) = previous_path {
        std::env::set_var("PATH", previous_path);
    } else {
        std::env::remove_var("PATH");
    }

    let tools = report
        .checks
        .iter()
        .find(|check| check.id == "tools")
        .unwrap();
    assert_eq!(tools.state, "unknown");
    assert!(tools
        .evidence
        .iter()
        .any(|item| item.contains("unsupported")));
    assert!(!marker.exists(), "unsupported package manager was spawned");
    // Windows cannot delete the catalog while it is open.
    let _ = std::fs::remove_dir_all(temp_root);
}

#[test]
fn project_doctor_keeps_non_javascript_lockfiles_separate_from_manager_inference() {
    let only_cargo = fixture("doctor-cargo-lock-only");
    std::fs::write(
        only_cargo.join("package.json"),
        r#"{"dependencies":{"react":"19"}}"#,
    )
    .unwrap();
    std::fs::write(only_cargo.join("Cargo.lock"), "version = 3\n").unwrap();
    let report = kazorbit_core::inspect_project_doctor(&only_cargo).unwrap();
    let dependencies = report
        .checks
        .iter()
        .find(|check| check.id == "dependencies")
        .unwrap();
    assert_eq!(dependencies.state, "warn");
    assert!(dependencies
        .evidence
        .iter()
        .any(|item| item.contains("Cargo.lock (cargo)")));
    assert!(!dependencies
        .evidence
        .iter()
        .any(|item| item.contains("ambiguous")));
    std::fs::remove_dir_all(only_cargo).unwrap();

    let pnpm_and_cargo = fixture("doctor-pnpm-cargo-locks");
    std::fs::write(
        pnpm_and_cargo.join("package.json"),
        r#"{"dependencies":{"react":"19"}}"#,
    )
    .unwrap();
    std::fs::write(
        pnpm_and_cargo.join("pnpm-lock.yaml"),
        "lockfileVersion: 9\n",
    )
    .unwrap();
    std::fs::write(pnpm_and_cargo.join("Cargo.lock"), "version = 3\n").unwrap();
    let report = kazorbit_core::inspect_project_doctor(&pnpm_and_cargo).unwrap();
    let dependencies = report
        .checks
        .iter()
        .find(|check| check.id == "dependencies")
        .unwrap();
    assert_eq!(dependencies.state, "pass");
    assert!(dependencies
        .evidence
        .iter()
        .any(|item| item.contains("pnpm-lock.yaml (pnpm)")));
    assert!(dependencies
        .evidence
        .iter()
        .any(|item| item.contains("Cargo.lock (cargo)")));
    assert!(!dependencies
        .evidence
        .iter()
        .any(|item| item.contains("ambiguous")));
    std::fs::remove_dir_all(pnpm_and_cargo).unwrap();
}

#[test]
fn project_doctor_honors_declared_javascript_manager_against_lockfiles() {
    let matching = fixture("doctor-declared-manager-match");
    std::fs::write(
        matching.join("package.json"),
        r#"{"packageManager":"pnpm@9.0.0","dependencies":{"react":"19"}}"#,
    )
    .unwrap();
    std::fs::write(matching.join("pnpm-lock.yaml"), "lockfileVersion: 9\n").unwrap();
    std::fs::write(matching.join("Cargo.lock"), "version = 3\n").unwrap();
    let report = kazorbit_core::inspect_project_doctor(&matching).unwrap();
    assert_eq!(
        report
            .checks
            .iter()
            .find(|check| check.id == "dependencies")
            .unwrap()
            .state,
        "pass"
    );
    std::fs::remove_dir_all(matching).unwrap();

    let mismatch = fixture("doctor-declared-manager-mismatch");
    std::fs::write(
        mismatch.join("package.json"),
        r#"{"packageManager":"npm@10.0.0","dependencies":{"react":"19"}}"#,
    )
    .unwrap();
    std::fs::write(mismatch.join("pnpm-lock.yaml"), "lockfileVersion: 9\n").unwrap();
    std::fs::write(mismatch.join("Cargo.lock"), "version = 3\n").unwrap();
    let report = kazorbit_core::inspect_project_doctor(&mismatch).unwrap();
    let dependencies = report
        .checks
        .iter()
        .find(|check| check.id == "dependencies")
        .unwrap();
    assert_eq!(dependencies.state, "warn");
    assert!(dependencies.summary.contains("different package manager"));
    std::fs::remove_dir_all(mismatch).unwrap();
}
