//! The setup file, moving a project, the two reports and what needs attention.

use kazorbit_core::{Catalog, RunState, ServiceHealth, ServiceSpec, ServiceState, Setup};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

struct Fixture(PathBuf);

impl Fixture {
    fn new(name: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root =
            std::env::temp_dir().join(format!("kazorbit-{name}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        Self(kazorbit_core::canonicalize(root).unwrap())
    }

    fn write(&self, name: &str, content: &str) {
        let path = self.0.join(name);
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

fn service(id: &str, cwd: &Path, args: &[&str], port: Option<u16>) -> ServiceSpec {
    ServiceSpec {
        id: id.into(),
        executable: "python3".into(),
        args: args.iter().map(|a| a.to_string()).collect(),
        cwd: cwd.to_string_lossy().into_owned(),
        port,
        ..ServiceSpec::default()
    }
}

fn shared(setups: &[Setup]) -> Vec<&Setup> {
    setups
        .iter()
        .filter(|setup| setup.id.starts_with("shared"))
        .collect()
}

#[test]
fn a_saved_setup_file_sets_the_project_up_on_another_computer() {
    let author = Fixture::new("author");
    author.write("shop/web/index.html", "");
    let root = author.0.join("shop");
    let mut catalog = author.catalog();
    let project = catalog.add_folder(&root).unwrap();
    let mut api = service("api", &root, &["-m", "http.server", "8123"], Some(8123));
    api.env_refs = vec!["DATABASE_URL".into()];
    let mut web = service("web", &root.join("web"), &["-V"], None);
    web.depends_on = vec!["api".into()];
    catalog
        .save_service_profile(&project.id, None, "Develop", &[api, web])
        .unwrap();

    assert!(catalog.export_setup_file(&project.id, false).unwrap());
    assert!(
        !catalog.export_setup_file(&project.id, false).unwrap(),
        "an existing file is left alone"
    );
    assert!(catalog.export_setup_file(&project.id, true).unwrap());
    let text = std::fs::read_to_string(root.join("kazorbit.json")).unwrap();
    assert!(!text.contains(author.0.to_str().unwrap()), "{text}");

    let reader = Fixture::new("reader");
    reader.write("copy/web/index.html", "");
    reader.write("copy/kazorbit.json", &text);
    let copy = reader.0.join("copy");
    let mut catalog = reader.catalog();
    let project = catalog.add_folder(&copy).unwrap();
    let setups = catalog.detect_setups(&project.id).unwrap();
    assert_eq!(setups[0].id, "shared-0", "it is offered first");
    assert_eq!(setups[0].title, "Develop");
    assert_eq!(
        setups[0].services[1].cwd,
        copy.join("web").to_str().unwrap()
    );
    assert!(setups[0].notes.iter().any(|n| n.contains("DATABASE_URL")));
    catalog
        .save_service_profile(&project.id, None, "Develop", &setups[0].services)
        .unwrap();
}

#[test]
fn a_setup_file_cannot_leave_the_project_hide_text_or_use_a_shell() {
    let fixture = Fixture::new("hostile");
    fixture.write("app/index.html", "");
    let root = fixture.0.join("app");
    let mut catalog = fixture.catalog();
    let project = catalog.add_folder(&root).unwrap();
    let file = |service: &str| {
        format!(r#"{{"kazorbit":1,"profiles":[{{"name":"Develop","services":[{service}]}}]}}"#)
    };
    for service in [
        r#"{"id":"a","executable":"python3","cwd":"../"}"#,
        r#"{"id":"a","executable":"python3","cwd":"/tmp"}"#,
        r#"{"id":"a","executable":"sh","args":["-c","id"]}"#,
        r#"{"id":"a","executable":"python3","args":["a\u202eb"]}"#,
        r#"{"id":"a","executable":"python3","port":80,"readiness":{"host":"10.0.0.1","port":80}}"#,
        r#"{"id":"a","executable":"python3","url":"http://example.com"}"#,
        r#"{"id":"a","executable":"python3","unexpected":true}"#,
    ] {
        fixture.write("app/kazorbit.json", &file(service));
        let setups = catalog.detect_setups(&project.id).unwrap();
        let found = shared(&setups);
        assert_eq!(found.len(), 1, "{service}");
        assert!(found[0].services.is_empty(), "{service}");
        assert!(!found[0].ready, "{service}");
    }
}

#[test]
fn private_paths_and_keys_are_not_written_into_the_setup_file() {
    let fixture = Fixture::new("private");
    fixture.write("app/index.html", "");
    let root = fixture.0.join("app");
    let mut catalog = fixture.catalog();
    let project = catalog.add_folder(&root).unwrap();
    let variable = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    let home = std::env::var(variable).unwrap();
    for arguments in [
        vec!["--data".to_string(), format!("{home}/data")],
        vec!["--password".to_string(), "hunter2".to_string()],
        vec!["API_KEY=abc".to_string()],
    ] {
        let mut spec = service("api", &root, &[], None);
        spec.args = arguments.clone();
        let saved = catalog
            .save_service_profile(&project.id, None, "Develop", &[spec])
            .unwrap();
        let error = catalog.export_setup_file(&project.id, true).unwrap_err();
        assert!(
            error.to_string().contains("cannot be shared"),
            "{arguments:?}: {error}"
        );
        assert!(!root.join("kazorbit.json").exists());
        catalog.remove_service_profile(&saved.id).unwrap();
    }
}

#[test]
fn a_moved_project_keeps_its_services_and_frees_its_old_folder() {
    let fixture = Fixture::new("move");
    fixture.write("before/web/package.json", "{}");
    fixture.write("before/package.json", "{}");
    let before = fixture.0.join("before");
    let after = fixture.0.join("after");
    let mut catalog = fixture.catalog();
    let project = catalog.add_folder(&before).unwrap();
    catalog
        .save_service_profile(
            &project.id,
            None,
            "Develop",
            &[service("web", &before.join("web"), &["-V"], None)],
        )
        .unwrap();
    std::fs::rename(&before, &after).unwrap();

    let moved = catalog.move_project(&project.id, &after).unwrap();
    assert_eq!(moved.id, project.id, "agent connections keep working");
    assert_eq!(moved.root, after.to_str().unwrap());
    let profiles = catalog.list_service_profiles(&project.id).unwrap();
    assert_eq!(
        profiles[0].services[0].cwd,
        after.join("web").to_str().unwrap()
    );
    let components = catalog
        .get_project(&project.id)
        .unwrap()
        .unwrap()
        .components;
    assert!(components
        .iter()
        .all(|c| c.root.starts_with(after.to_str().unwrap())));

    fixture.write("before/web/package.json", "{}");
    let again = catalog.add_folder(&before).unwrap();
    assert_ne!(again.id, project.id);
    assert!(catalog.move_project(&again.id, &after).is_err());
}

#[test]
fn reports_hide_secrets_and_name_variables_without_their_values() {
    let fixture = Fixture::new("reports");
    fixture.write("app/.env.example", "API_TOKEN=\nDATABASE_URL=\n");
    fixture.write("app/.env", "API_TOKEN=live-value\n");
    let root = fixture.0.join("app");
    let mut catalog = fixture.catalog();
    let project = catalog.add_folder(&root).unwrap();
    let mut api = service("api", &root, &["--token", "hunter2"], Some(8000));
    api.env_refs = vec!["API_TOKEN".into()];
    catalog
        .save_service_profile(&project.id, None, "Develop", std::slice::from_ref(&api))
        .unwrap();

    let failed = ServiceState {
        id: "api".into(),
        state: RunState::Failed,
        health: ServiceHealth::Failed,
        pid: None,
        port: Some(8000),
        message: Some("exited with status 1".into()),
        logs: vec!["connecting with PASSWORD=swordfish".into()],
    };
    let report = catalog
        .failure_report(&project.id, "api", Some(&api), &failed)
        .unwrap();
    assert!(report.contains("python3 --token <redacted>"), "{report}");
    assert!(report.contains("PASSWORD=<redacted>"), "{report}");
    assert!(report.contains("exited with status 1"), "{report}");
    assert!(!report.contains("swordfish") && !report.contains("hunter2"));

    let handover = catalog.handover_report(&project.id).unwrap();
    assert!(handover.contains("## How to run it"), "{handover}");
    assert!(handover.contains("`DATABASE_URL`"), "{handover}");
    assert!(!handover.contains("live-value") && !handover.contains("hunter2"));
}

#[test]
fn attention_reports_work_that_exists_only_here_and_shared_ports() {
    let fixture = Fixture::new("attention");
    fixture.write("one/package.json", "{}");
    fixture.write("two/index.html", "");
    let one = fixture.0.join("one");
    let two = fixture.0.join("two");
    git(&one, &["init", "-q", "-b", "main"]);
    git(&one, &["add", "."]);
    git(&one, &["commit", "-qm", "first"]);
    let mut catalog = fixture.catalog();
    let first = catalog.add_folder(&one).unwrap();
    let second = catalog.add_folder(&two).unwrap();
    let titles = |catalog: &Catalog, id: &str| {
        catalog
            .attention(id)
            .unwrap()
            .into_iter()
            .map(|item| item.title)
            .collect::<Vec<_>>()
    };

    assert_eq!(titles(&catalog, &first.id), ["No remote repository"]);
    assert_eq!(titles(&catalog, &second.id), ["Not under version control"]);

    git(&fixture.0, &["init", "-q", "--bare", "remote.git"]);
    let remote = fixture.0.join("remote.git");
    git(&one, &["remote", "add", "origin", remote.to_str().unwrap()]);
    git(&one, &["push", "-q", "origin", "main"]);
    assert!(titles(&catalog, &first.id).is_empty());
    git(&one, &["commit", "-qm", "second", "--allow-empty"]);
    fixture.write("one/notes.txt", "draft");
    assert_eq!(
        titles(&catalog, &first.id),
        ["Changes not committed", "1 commit not pushed"]
    );
    // A plain push is only offered once the branch knows where to go.
    let push = |catalog: &Catalog| catalog.attention(&first.id).unwrap()[1].action;
    assert_eq!(push(&catalog), "terminal");
    git(&one, &["branch", "-q", "--set-upstream-to=origin/main"]);
    assert_eq!(push(&catalog), "push");

    for (id, root) in [(&first.id, &one), (&second.id, &two)] {
        catalog
            .save_service_profile(
                id,
                None,
                "Develop",
                &[service("web", root, &[], Some(5173))],
            )
            .unwrap();
    }
    let clashes = catalog.port_clashes().unwrap();
    assert_eq!(clashes.len(), 2);
    assert_eq!(clashes[0].title, "Port 5173 is also used by two");

    std::fs::remove_dir_all(&two).unwrap();
    assert_eq!(titles(&catalog, &second.id), ["Folder is missing"]);
}

#[test]
fn a_nested_app_can_be_pointed_at_another_folder() {
    let fixture = Fixture::new("component");
    fixture.write("app/web/package.json", "{}");
    fixture.write("app/site/index.html", "");
    let root = fixture.0.join("app");
    let mut catalog = fixture.catalog();
    let project = catalog.add_folder(&root).unwrap();
    let before = catalog
        .add_component(&project.id, "Front", &root.join("web"))
        .unwrap();

    let after = catalog
        .move_component(&before.id, &root.join("site"))
        .unwrap();
    assert_eq!(after.name, "Front");
    assert_eq!(after.root, root.join("site").to_str().unwrap());
    let components = catalog
        .get_project(&project.id)
        .unwrap()
        .unwrap()
        .components;
    assert!(components.iter().all(|c| c.id != before.id));
    assert!(catalog.move_component(&after.id, &fixture.0).is_err());
}
