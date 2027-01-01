//! One test per defect found before the beta.
// Built on shell scripts; tests/windows.rs covers Windows.
#![cfg(unix)]

use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use kazorbit_core::{Catalog, RunKind, RunRequest, ServiceManager, ServiceSpec};
use serde_json::{json, Value};

struct Fixture(PathBuf);

impl Fixture {
    fn new(name: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let path = std::env::temp_dir().join(format!(
            "kazorbit-regression-{name}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(std::fs::canonicalize(path).unwrap())
    }

    fn write(&self, path: &str, content: &str) {
        let path = self.0.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }

    fn catalog(&self) -> Catalog {
        Catalog::open(&self.0.join("catalog.sqlite")).unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn git(directory: &Path, arguments: &[&str]) {
    let output = Command::new("git")
        .current_dir(directory)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .args(["-c", "user.name=fixture"])
        .args(["-c", "user.email=fixture@example.invalid"])
        .args(arguments)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {arguments:?}: {output:?}");
}

#[test]
fn a_catalog_this_build_did_not_make_is_left_alone() {
    let fixture = Fixture::new("schema");
    let database = fixture.0.join("catalog.sqlite");
    drop(fixture.catalog());
    let mode = std::fs::metadata(&database).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);

    for (version, word) in [(2, "pre-release"), (999, "newer")] {
        sqlite::Connection::open(&database)
            .unwrap()
            .execute_batch(&format!("PRAGMA user_version = {version}"))
            .unwrap();
        for opened in [Catalog::open(&database), Catalog::open_read_only(&database)] {
            let error = opened.err().unwrap().to_string();
            assert!(error.contains(word), "{error}");
        }
    }
}

#[test]
fn an_unreadable_folder_does_not_abort_a_scan() {
    let fixture = Fixture::new("unreadable");
    fixture.write("work/good/package.json", "{}");
    fixture.write("work/locked/package.json", "{}");
    let locked = fixture.0.join("work/locked");
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o0)).unwrap();

    let report = fixture
        .catalog()
        .scan_root(&fixture.0.join("work"), Some(3), &[]);
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
    let report = report.unwrap();

    assert!(report.projects.iter().any(|project| project.name == "good"));
    assert!(report.skipped.iter().any(|entry| entry.contains("locked")));
}

#[test]
fn many_untracked_files_do_not_turn_git_status_unknown() {
    let fixture = Fixture::new("untracked");
    let repo = fixture.0.join("repo");
    fixture.write("repo/package.json", "{}");
    git(&repo, &["init", "-q"]);
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-qm", "first"]);
    for index in 0..3_000 {
        fixture.write(
            &format!("repo/a-rather-long-untracked-file-name-{index:05}.txt"),
            "x",
        );
    }
    let project = fixture.catalog().add_folder(&repo).unwrap();
    assert_eq!(project.git.state, "known");
    assert_eq!(project.git.dirty, Some(true));
}

#[test]
fn a_removed_component_stays_removed_and_a_missing_folder_is_flagged() {
    let fixture = Fixture::new("components");
    fixture.write("app/package.json", r#"{"workspaces":["web"]}"#);
    fixture.write("app/web/package.json", "{}");
    let root = fixture.0.join("app");
    let mut catalog = fixture.catalog();
    let project = catalog.add_folder(&root).unwrap();
    assert!(!project.missing);
    let component = catalog
        .get_project(&project.id)
        .unwrap()
        .unwrap()
        .components[0]
        .clone();

    catalog.merge_component(&component.id).unwrap();
    catalog.refresh_project(&project.id).unwrap();
    catalog.add_folder(&root).unwrap();
    assert!(catalog
        .get_project(&project.id)
        .unwrap()
        .unwrap()
        .components
        .is_empty());

    std::fs::remove_dir_all(&root).unwrap();
    assert!(catalog.refresh_project(&project.id).unwrap().missing);
}

#[test]
fn a_folder_outside_git_has_no_last_commit() {
    let fixture = Fixture::new("plain");
    fixture.write("app/package.json", "{}");
    let project = fixture
        .catalog()
        .add_folder(&fixture.0.join("app"))
        .unwrap();
    let encoded = serde_json::to_value(project).unwrap();
    assert_eq!(encoded["git"]["state"], "not-repository");
    assert!(encoded["git"]["last_commit"].is_null());
}

#[test]
fn a_folder_inside_a_repository_reads_that_repository_but_only_its_own_changes() {
    let fixture = Fixture::new("nested");
    fixture.write("shop/web/package.json", "{}");
    fixture.write("shop/api/package.json", "{}");
    fixture.write("shop/scratch/package.json", "{}");
    fixture.write("shop/.gitignore", "scratch/\n");
    let shop = fixture.0.join("shop");
    git(&shop, &["init", "-q", "-b", "trunk"]);
    git(&shop, &["add", "."]);
    git(&shop, &["commit", "-qm", "Open the shop"]);

    let mut catalog = fixture.catalog();
    fixture.write("shop/api/package.json", "{ \"name\": \"api\" }");
    let web = catalog.add_folder(&shop.join("web")).unwrap();
    let encoded = serde_json::to_value(&web).unwrap();
    assert_eq!(encoded["git"]["state"], "known");
    assert_eq!(encoded["git"]["branch"], "trunk");
    assert_eq!(encoded["git"]["last_commit"]["subject"], "Open the shop");
    assert_eq!(
        web.git.dirty,
        Some(false),
        "a sibling's change is not its own"
    );

    fixture.write("shop/web/new.txt", "draft");
    let web = catalog.refresh_project(&web.id).unwrap();
    assert_eq!(web.git.dirty, Some(true));

    let scratch = catalog.add_folder(&shop.join("scratch")).unwrap();
    assert_eq!(scratch.git.state, "not-repository");
}

/// The read-only MCP server is a separate process, so status and logs have to
/// travel through the catalog.
#[test]
fn mcp_reports_the_real_status_and_redacted_logs_of_a_running_service() {
    let fixture = Fixture::new("mcp-live");
    fixture.write("app/package.json", "{}");
    let root = fixture.0.join("app");
    let database = fixture.0.join("catalog.sqlite");
    let mut catalog = fixture.catalog();
    let project = catalog.add_folder(&root).unwrap();
    let manager = ServiceManager::default();
    manager
        .launch(RunRequest {
            project_id: project.id.clone(),
            kind: RunKind::Profile,
            name: "Develop".into(),
            profile_id: None,
            project_root: root.to_string_lossy().into_owned(),
            services: vec![ServiceSpec {
                id: "web".into(),
                executable: "python3".into(),
                args: vec![
                    "-u".into(),
                    "-c".into(),
                    "print('listening'); print('API_TOKEN=abc123secret'); __import__('time').sleep(30)"
                        .into(),
                ],
                cwd: root.to_string_lossy().into_owned(),
                ..ServiceSpec::default()
            }],
        })
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while manager.list_runs()[0].services[0].logs.len() < 2 {
        assert!(Instant::now() < deadline, "no output");
        std::thread::sleep(Duration::from_millis(20));
    }
    catalog.save_run_snapshots(&manager.snapshots()).unwrap();
    catalog
        .set_agent_projects(std::slice::from_ref(&project.id), true)
        .unwrap();
    catalog
        .save_agent_access(&kazorbit_core::AgentAccess {
            logs: true,
            ..Default::default()
        })
        .unwrap();

    let mut child = Command::new(env!("CARGO_BIN_EXE_kazorbit-mcp"))
        .arg("--catalog")
        .arg(&database)
        .args(["--project-id", &project.id])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let mut stdin = child.stdin.take().unwrap();
        for request in [
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"t","version":"1"}}}),
            json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"get_service_status","arguments":{}}}),
            json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"get_recent_logs","arguments":{"limit":20}}}),
        ] {
            writeln!(stdin, "{request}").unwrap();
        }
    }
    let output = child.wait_with_output().unwrap();
    let responses: Vec<Value> = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let status = &responses[1]["result"]["structuredContent"]["data"];
    assert_eq!(status["state"], "running", "{status}");
    let logs = responses[2].to_string();
    assert!(logs.contains("listening"), "{logs}");
    assert!(!logs.contains("abc123secret"), "{logs}");
}

#[test]
fn a_filter_with_a_name_that_is_not_utf8_never_runs() {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;

    let fixture = Fixture::new("filter-bytes");
    let repository = fixture.0.join("repo");
    std::fs::create_dir_all(&repository).unwrap();
    git(&repository, &["init", "-q"]);
    let marker = fixture.0.join("ran");

    let mut config = std::fs::read(repository.join(".git/config")).unwrap();
    config.extend_from_slice(b"[filter \"\xff\"]\n\tclean = touch ");
    config.extend_from_slice(marker.as_os_str().as_encoded_bytes());
    config.extend_from_slice(b"; cat\n");
    std::fs::write(repository.join(".git/config"), config).unwrap();
    std::fs::write(
        repository.join(".gitattributes"),
        OsString::from_vec(b"f.txt filter=\xff\n".to_vec()).into_encoded_bytes(),
    )
    .unwrap();
    std::fs::write(repository.join("f.txt"), "one\n").unwrap();
    git(&repository, &["add", "."]);
    std::fs::write(repository.join("f.txt"), "two\n").unwrap();
    std::fs::remove_file(&marker).unwrap();

    let project = fixture.catalog().add_folder(&repository).unwrap();

    assert!(!marker.exists(), "adding the folder ran its filter");
    assert_eq!(project.git.state, "unknown");
}

/// The paths cleanup would offer to move.
fn offered(root: &Path) -> Vec<String> {
    kazorbit_core::preview_cleanup(root)
        .unwrap()
        .items
        .into_iter()
        .map(|item| item.relative_path)
        .collect()
}

#[test]
fn cleanup_leaves_folders_holding_files_git_does_not_ignore() {
    let fixture = Fixture::new("keep-unignored");
    fixture.write("package.json", "{}");
    fixture.write(".gitignore", "build/*\n!build/installer.nsh\n");
    git(&fixture.0, &["init", "-q"]);
    fixture.write("build/output.js", "generated");
    assert_eq!(offered(&fixture.0), ["build"]);

    fixture.write("build/installer.nsh", "written by hand");

    assert!(offered(&fixture.0).is_empty());
}

#[test]
fn cleanup_leaves_a_target_folder_holding_the_users_files() {
    let fixture = Fixture::new("maven-target");
    fixture.write("pom.xml", "<project/>");
    fixture.write(".gitignore", "target/*\n!target/keep.txt\n");
    git(&fixture.0, &["init", "-q"]);
    fixture.write("target/classes/App.class", "built");
    assert_eq!(offered(&fixture.0), ["target"]);

    fixture.write("target/h2/data.db", "rows");
    assert!(offered(&fixture.0).is_empty());
    std::fs::remove_dir_all(fixture.0.join("target/h2")).unwrap();
    fixture.write("target/keep.txt", "written by hand");
    assert!(offered(&fixture.0).is_empty());
}

#[test]
fn cleanup_does_not_offer_what_came_inside_an_installed_package() {
    let fixture = Fixture::new("leftover-packages");
    fixture.write(".gitignore", "node_modules/\n");
    git(&fixture.0, &["init", "-q"]);
    // Its own package.json is gone, so it is not offered whole.
    fixture.write("web/node_modules/react/package.json", "{}");
    fixture.write("web/node_modules/react/dist/react.js", "published");
    assert!(offered(&fixture.0).is_empty());
}

#[cfg(unix)]
#[test]
fn a_project_reached_through_a_new_link_is_followed() {
    let fixture = Fixture::new("linked-parent");
    fixture.write("before/app/package.json", "{}");
    fixture.write("other/package.json", "{}");
    let mut catalog = fixture.catalog();
    let app = catalog.add_folder(&fixture.0.join("before/app")).unwrap();
    std::fs::rename(fixture.0.join("before"), fixture.0.join("after")).unwrap();
    std::os::unix::fs::symlink(fixture.0.join("after"), fixture.0.join("before")).unwrap();
    fixture.write("after/app/Cargo.toml", "[package]\nname = \"app\"\n");

    let found = catalog.refresh_project(&app.id).unwrap();

    assert!(found.root.ends_with("after/app"), "{}", found.root);
    assert!(found.stacks.contains(&"Rust".to_string()), "{found:?}");

    // Not onto a folder that is a project already, nor while its services run.
    let other = catalog.add_folder(&fixture.0.join("other")).unwrap();
    std::fs::rename(fixture.0.join("other"), fixture.0.join("spare")).unwrap();
    std::os::unix::fs::symlink(fixture.0.join("after/app"), fixture.0.join("other")).unwrap();
    assert_eq!(catalog.refresh_project(&other.id).unwrap().root, other.root);
    std::fs::remove_file(fixture.0.join("other")).unwrap();
    std::os::unix::fs::symlink(fixture.0.join("spare"), fixture.0.join("other")).unwrap();
    let kept = catalog.refresh_running_project(&other.id).unwrap();
    assert_eq!(kept.root, other.root);
}

#[cfg(target_os = "linux")]
#[test]
fn a_folder_whose_name_is_not_text_is_refused() {
    use std::os::unix::ffi::OsStrExt;
    let fixture = Fixture::new("not-text");
    let folder = fixture.0.join(std::ffi::OsStr::from_bytes(b"caf\xe9"));
    std::fs::create_dir(&folder).unwrap();
    let mut catalog = fixture.catalog();
    let error = catalog.add_folder(&folder).unwrap_err().to_string();
    assert!(error.contains("UTF-8"), "{error}");
}

#[test]
fn a_git_status_that_cannot_be_read_is_not_called_clean() {
    let fixture = Fixture::new("damaged-index");
    fixture.write("f.txt", "one");
    git(&fixture.0, &["init", "-q"]);
    git(&fixture.0, &["add", "."]);
    assert_eq!(kazorbit_core::sync_state(&fixture.0).unwrap().changed, 1);
    std::fs::write(fixture.0.join(".git/index"), "damaged").unwrap();
    assert!(kazorbit_core::sync_state(&fixture.0).is_err());
}

#[test]
fn cleanup_respects_an_outer_repository_that_tracks_the_files() {
    let fixture = Fixture::new("outer-tracked");
    fixture.write("sub/package.json", "{}");
    fixture.write("sub/node_modules/patched.js", "patched by hand");
    git(&fixture.0, &["init", "-q"]);
    git(&fixture.0, &["add", "-f", "sub/node_modules/patched.js"]);
    git(&fixture.0.join("sub"), &["init", "-q"]);

    assert!(offered(&fixture.0.join("sub")).is_empty());
}

#[test]
fn cleanup_leaves_a_database_inside_a_virtual_environment() {
    let fixture = Fixture::new("venv-data");
    fixture.write("pyproject.toml", "[project]\nname='x'\n");
    fixture.write(".venv/pyvenv.cfg", "home = /usr/bin\n");
    fixture.write(".venv/lib/pkg/fixtures.db", "shipped with a package");
    assert_eq!(offered(&fixture.0), [".venv"]);

    fixture.write(".venv/app.db-wal", "the user's data");

    assert!(offered(&fixture.0).is_empty());
}

#[test]
fn a_folder_name_that_ends_in_a_space_is_not_its_neighbour() {
    let typed = kazorbit_core::expand_tilde("  /projects/app ");
    assert_eq!(typed, std::path::Path::new("/projects/app "));
}

#[test]
fn moving_a_project_keeps_removed_apps_removed() {
    let fixture = Fixture::new("moved");
    fixture.write("app/package.json", r#"{"workspaces":["web"]}"#);
    fixture.write("app/web/package.json", "{}");
    let mut catalog = fixture.catalog();
    let project = catalog.add_folder(&fixture.0.join("app")).unwrap();
    let component = catalog
        .get_project(&project.id)
        .unwrap()
        .unwrap()
        .components[0]
        .clone();
    catalog.merge_component(&component.id).unwrap();

    std::fs::rename(fixture.0.join("app"), fixture.0.join("elsewhere")).unwrap();
    catalog
        .move_project(&project.id, &fixture.0.join("elsewhere"))
        .unwrap();

    let moved = catalog.get_project(&project.id).unwrap().unwrap();
    assert!(moved.components.is_empty(), "{:?}", moved.components);
}

#[test]
fn a_missing_folder_still_lists_its_profiles() {
    let fixture = Fixture::new("gone");
    fixture.write("app/package.json", "{}");
    let root = fixture.0.join("app");
    let mut catalog = fixture.catalog();
    let project = catalog.add_folder(&root).unwrap();
    let service = ServiceSpec {
        id: "web".into(),
        executable: "true".into(),
        cwd: root.to_string_lossy().into_owned(),
        ..ServiceSpec::default()
    };
    let saved = catalog
        .save_service_profile(&project.id, None, "Develop", &[service])
        .unwrap();
    std::fs::remove_dir_all(&root).unwrap();

    assert!(catalog.get_service_profile(&saved.id).unwrap().is_some());
    assert!(catalog.remove_service_profile(&saved.id).unwrap());
}

#[test]
fn an_editor_uninstalled_since_does_not_stop_settings_being_saved() {
    let fixture = Fixture::new("settings");
    let editor = fixture.0.join("editor");
    std::fs::write(&editor, "#!/bin/sh\n").unwrap();
    std::fs::set_permissions(&editor, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut catalog = fixture.catalog();
    let mut settings = catalog.settings().unwrap();
    settings.editor = Some(editor.to_string_lossy().into_owned());
    catalog.save_settings(&settings).unwrap();
    std::fs::remove_file(&editor).unwrap();

    settings.stop_background_on_exit = true;
    catalog.save_settings(&settings).unwrap();
    settings.editor = Some("no-such-program".into());
    assert!(catalog.save_settings(&settings).is_err());
}

#[test]
fn measuring_again_does_not_cancel_a_cleanup_already_on_screen() {
    let fixture = Fixture::new("measured");
    fixture.write("app/package.json", "{}");
    fixture.write("app/node_modules/dep/index.js", "x");
    let root = fixture.0.join("app");
    let first = kazorbit_core::preview_cleanup(&root).unwrap();
    assert!(!first.items.is_empty());
    // Plans are stamped to the second.
    std::thread::sleep(Duration::from_millis(1100));
    kazorbit_core::preview_cleanup(&root).unwrap();

    let receipt = kazorbit_core::execute_cleanup_plan(&first, true, false).unwrap();
    assert_eq!(receipt.state, "completed", "{}", receipt.message);
}

#[test]
fn narrowing_a_project_to_a_subfolder_keeps_paths_that_still_lead_there() {
    let fixture = Fixture::new("narrowed");
    fixture.write("repo/app/web/package.json", "{}");
    let mut catalog = fixture.catalog();
    let project = catalog.add_folder(&fixture.0.join("repo")).unwrap();
    let web = fixture.0.join("repo/app/web").canonicalize().unwrap();
    let component = catalog.add_component(&project.id, "web", &web).unwrap();

    catalog
        .move_project(&project.id, &fixture.0.join("repo/app"))
        .unwrap();

    let moved = catalog.get_project(&project.id).unwrap().unwrap();
    assert!(
        moved.components.iter().any(|c| c.root == component.root),
        "{:?}",
        moved.components
    );
}

#[test]
fn a_nested_app_of_another_project_is_not_taken_over() {
    let fixture = Fixture::new("owned-elsewhere");
    fixture.write("outer/inner/web/package.json", "{}");
    let mut catalog = fixture.catalog();
    let inner = catalog.add_folder(&fixture.0.join("outer/inner")).unwrap();
    let outer = catalog.add_folder(&fixture.0.join("outer")).unwrap();
    let web = fixture.0.join("outer/inner/web");
    catalog.add_component(&inner.id, "web", &web).unwrap();

    assert!(catalog.add_component(&outer.id, "web", &web).is_err());
}

#[test]
fn a_project_narrowed_to_a_nested_app_is_not_listed_inside_itself() {
    let fixture = Fixture::new("to-app");
    fixture.write("repo/app/package.json", "{}");
    let mut catalog = fixture.catalog();
    let project = catalog.add_folder(&fixture.0.join("repo")).unwrap();
    let app = fixture.0.join("repo/app").canonicalize().unwrap();
    catalog.add_component(&project.id, "app", &app).unwrap();

    catalog.move_project(&project.id, &app).unwrap();

    let moved = catalog.get_project(&project.id).unwrap().unwrap();
    assert!(moved.components.is_empty(), "{:?}", moved.components);
}

#[test]
fn a_removed_project_stays_removed_until_it_is_added_by_hand() {
    let fixture = Fixture::new("dismissed");
    fixture.write("all/app/package.json", "{}");
    let mut catalog = fixture.catalog();
    let root = fixture.0.join("all");
    let found = catalog.scan_root(&root, None, &[]).unwrap().projects;
    catalog.remove_project(&found[0].id).unwrap();

    let again = catalog.scan_root(&root, None, &[]).unwrap();
    assert!(again.projects.is_empty(), "{:?}", again.projects);
    assert_eq!(again.removed, 1);

    catalog.add_folder(&root.join("app")).unwrap();
    assert_eq!(
        catalog.scan_root(&root, None, &[]).unwrap().projects.len(),
        1
    );
}

#[test]
fn a_library_from_the_previous_schema_is_upgraded_and_keeps_its_projects() {
    let fixture = Fixture::new("upgrade");
    fixture.write("app/package.json", "{}");
    let database = fixture.0.join("catalog.sqlite");
    let id = Catalog::open(&database)
        .unwrap()
        .add_folder(&fixture.0.join("app"))
        .unwrap()
        .id;
    sqlite::Connection::open(&database)
        .unwrap()
        .execute_batch("DROP TABLE removed_projects; PRAGMA user_version = 3")
        .unwrap();

    let mut catalog = Catalog::open(&database).unwrap();
    assert!(catalog.get_project(&id).unwrap().is_some());
    assert!(catalog.remove_project(&id).unwrap());
}
