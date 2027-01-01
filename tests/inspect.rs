//! Looking a project over, copying it out and tidying its repository.

use kazorbit_core::{
    export_plan, export_project, plan_task, runtime_checks, security_scan, Catalog, Run, RunKind,
    RunState, SecurityKind, ServiceHealth, ServiceSpec, ServiceState, TaskKind, TaskManager,
    TaskState,
};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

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

    fn write(&self, name: &str, content: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, content).unwrap();
        path
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn git(directory: &Path, arguments: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(directory)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .args(["-c", "user.name=fixture"])
        .args(["-c", "user.email=fixture@example.invalid"])
        .args(["-c", "init.defaultBranch=main"])
        .args(arguments)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {arguments:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

// Put together here so that no scanner takes this file for a leak.
fn github_key() -> String {
    format!("ghp_{}", "9aZk3LmQ7pXr2TvB8nWc4DyF6hJs1GuE0oIt")
}

fn private_key() -> String {
    let line = "MIIEowIBAAKCAQEA0vQh7kPz9TqYc4mN2bRx8sLdW5fJ3aGeHu6iKoP1nMtVyZr";
    format!("-----BEGIN RSA {0}-----\n{line}\n{line}\n", "PRIVATE KEY")
}

const PASSWORD: &str = "Zq8vT2mLx9Wd";

#[test]
fn secrets_are_found_without_ever_being_repeated() {
    let project = Fixture::new("scan");
    let key = github_key();
    project.write(".gitignore", ".env.production\nnode_modules/\n");
    project.write(".env", "APP_SECRET=zzTopSecretValue42\n");
    project.write(".env.local", "OTHER=anotherSecretValue77\n");
    project.write(".env.production", &format!("TOKEN={key}\n"));
    project.write(".env.example", "TOKEN=\n");
    project.write("src/client.js", &format!("\nconst t = \"{key}\";\n"));
    project.write(
        "config.yml",
        &format!("url: postgres://app:{PASSWORD}@db.internal/shop\n"),
    );
    project.write("deploy/server", &private_key());
    project.write("node_modules/x/index.js", &format!("k='{key}'\n"));
    project.write("image.bin", &format!("\0{key}"));
    project.write("huge.txt", &format!("{key}\n{}", "x".repeat(2 << 20)));
    git(&project.0, &["init", "-q"]);
    git(&project.0, &["add", ".env", "src", ".gitignore"]);

    #[cfg(unix)]
    let outside = {
        let outside = Fixture::new("scan-outside");
        outside.write("secret.txt", &key);
        std::os::unix::fs::symlink(&outside.0, project.0.join("linked")).unwrap();
        std::os::unix::fs::symlink(outside.0.join("secret.txt"), project.0.join("link.txt"))
            .unwrap();
        outside
    };

    let scan = security_scan(&project.0).unwrap();
    #[cfg(unix)]
    drop(outside);
    let found: Vec<_> = scan
        .findings
        .iter()
        .map(|f| (f.path.as_str(), f.kind, f.line, f.tracked))
        .collect();
    assert_eq!(
        found,
        [
            (".env", SecurityKind::EnvTracked, None, true),
            (".env.local", SecurityKind::EnvExposed, None, false),
            ("config.yml", SecurityKind::UrlPassword, Some(1), false),
            ("deploy/server", SecurityKind::PrivateKey, Some(1), false),
            ("src/client.js", SecurityKind::Token, Some(2), true),
        ]
    );
    assert!(!scan.truncated && scan.scanned >= 5, "{scan:?}");
    let shown = serde_json::to_string(&scan).unwrap();
    for secret in [
        &key[4..],
        PASSWORD,
        "zzTopSecretValue42",
        "anotherSecretValue77",
        "MIIEowIBAAK",
    ] {
        assert!(!shown.contains(secret), "{shown}");
    }
    assert!(shown.contains(r#""kind":"env-tracked""#), "{shown}");
}

#[test]
fn versions_are_read_from_the_projects_files() {
    let project = Fixture::new("runtimes");
    project.write(".nvmrc", "lts/iron\n");
    project.write(
        "package.json",
        r#"{"engines":{"node":">=1"},"dependencies":{}}"#,
    );
    project.write("web/package.json", r#"{"engines":{"node":"^0.0.1"}}"#);
    project.write("go.mod", "module x\n\ngo 999.0 // far off\n");
    project.write(
        "Cargo.toml",
        "[package]\nname = \"x\"\nrust-version = \"1.0\" # old\n",
    );
    project.write("rust-toolchain", "stable\n");
    project.write(
        "pubspec.yaml",
        "name: x\nenvironment:\n  sdk: '>=3.0.0 <4.0.0'\n  flutter: \">=999.0.0\"\n",
    );
    project.write(".tool-versions", "ruby system\nzig 1.0\n");
    let checks = runtime_checks(&project.0).unwrap();
    let state = |source: &str, tool: &str| {
        let check = checks
            .iter()
            .find(|c| c.source == source && c.tool == tool)
            .unwrap_or_else(|| panic!("{source} {tool}: {checks:?}"));
        assert_eq!(
            check.state == "missing",
            check.installed.is_none() && check.state != "unknown"
        );
        check.state.as_str()
    };
    assert!(["unknown", "missing"].contains(&state(".nvmrc", "Node")));
    assert!(["ok", "missing"].contains(&state("package.json", "Node")));
    assert!(["mismatch", "missing"].contains(&state("web/package.json", "Node")));
    assert!(["mismatch", "missing"].contains(&state("go.mod", "Go")));
    assert!(["ok", "missing"].contains(&state("Cargo.toml", "Rust")));
    assert!(["unknown", "missing"].contains(&state("rust-toolchain", "Rust")));
    assert!(["unknown", "missing"].contains(&state(".tool-versions", "Ruby")));
    assert!(state("pubspec.yaml", "Flutter") != "ok");
    state("pubspec.yaml", "Dart");
    assert_eq!(checks.len(), 9, "{checks:?}");
}

#[test]
fn saved_services_are_checked_without_being_started() {
    let library = Fixture::new("diagnose-library");
    let project = Fixture::new("diagnose");
    project.write("web/index.html", "");
    let mut catalog = Catalog::open(&library.0.join("catalog.sqlite")).unwrap();
    let id = catalog.add_folder(&project.0).unwrap().id;
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = taken.local_addr().unwrap().port();
    let service = |name: &str, executable: &str, cwd: &Path| ServiceSpec {
        id: name.into(),
        executable: executable.into(),
        cwd: cwd.to_string_lossy().into_owned(),
        ..ServiceSpec::default()
    };
    let mut broken = service("broken", "kazorbit-no-such-program", &project.0);
    broken.env_refs = vec!["KAZORBIT_SURELY_UNSET".into()];
    let mut blocked = service("blocked", "git", &project.0);
    blocked.port = Some(port);
    let fine = service("fine", "git", &project.0);
    let gone = service("gone", "git", &project.0.join("web"));
    let profile = catalog
        .save_service_profile(&id, None, "All", &[broken, blocked, fine, gone])
        .unwrap();
    std::fs::remove_dir_all(project.0.join("web")).unwrap();

    let report = catalog.service_diagnostics(&id, &[]).unwrap();
    let of = |name: &str| -> Vec<(&str, &str)> {
        report
            .iter()
            .filter(|found| found.service == name && found.profile == "All")
            .map(|found| (found.level.as_str(), found.detail.as_str()))
            .collect()
    };
    assert_eq!(of("fine"), [("good", "Ready to start")]);
    assert_eq!(of("broken").len(), 2, "{report:?}");
    assert!(of("broken").iter().all(|(level, _)| *level == "bad"));
    assert!(of("blocked")[0].1.contains("already taken"), "{report:?}");
    assert!(of("gone")[0].1.contains("does not exist"), "{report:?}");

    // The same port, held by this very service as Kazorbit runs it.
    let run = Run {
        project_id: id.clone(),
        kind: RunKind::Profile,
        name: "All".into(),
        profile_id: Some(profile.id),
        state: RunState::Running,
        services: vec![ServiceState {
            id: "blocked".into(),
            state: RunState::Running,
            health: ServiceHealth::Ready,
            pid: None,
            port: Some(port),
            message: None,
            logs: Vec::new(),
        }],
        message: None,
    };
    let report = catalog.service_diagnostics(&id, &[run]).unwrap();
    let blocked = report.iter().find(|f| f.service == "blocked").unwrap();
    assert!(
        blocked.level == "good" && blocked.detail.contains("this service"),
        "{blocked:?}"
    );
}

#[test]
fn an_exported_copy_holds_no_secrets_history_or_dependencies() {
    let project = Fixture::new("export");
    let key = private_key();
    for (path, content) in [
        ("src/main.js", "x"),
        ("package.json", "{}"),
        (".env", "A=secret"),
        (".env.example", "A="),
        ("config/prod.env", "x"),
        ("config/notes.txt", key.as_str()),
        ("config/id_rsa", "x"),
        (".git/config", "x"),
        (".aws/credentials", "x"),
        ("node_modules/a/index.js", "x"),
        ("dist/app.js", "x"),
    ] {
        project.write(path, content);
    }
    let out = Fixture::new("export-out");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&out.0, project.0.join("away")).unwrap();

    let plan = export_plan(&project.0).unwrap();
    assert_eq!((plan.files, plan.too_large), (3, false), "{plan:?}");
    for path in [".env", "config/notes.txt", "node_modules", "dist", ".git"] {
        assert!(plan.left_out.iter().any(|p| p == path), "{path}: {plan:?}");
    }

    let destination = out.0.join("copy");
    let receipt = export_project(&project.0, &destination).unwrap();
    assert_eq!((receipt.files, receipt.bytes), (plan.files, plan.bytes));
    assert!(destination.join("src/main.js").is_file());
    assert!(destination.join(".env.example").is_file());
    for absent in [
        ".env",
        ".git",
        ".aws",
        "node_modules",
        "dist",
        "config/prod.env",
        "config/notes.txt",
        "config/id_rsa",
        "away",
    ] {
        assert!(
            destination.join(absent).symlink_metadata().is_err(),
            "{absent}"
        );
    }

    // An existing folder is neither filled nor removed.
    assert!(export_project(&project.0, &destination).is_err());
    assert!(destination.join("src/main.js").is_file());
    assert!(export_project(&project.0, &project.0.join("copy")).is_err());
    assert!(export_project(&project.0, &project.0.join("src/../copy")).is_err());
    assert!(export_project(&project.0, Path::new("relative-copy")).is_err());
    assert!(export_project(&project.0, &out.0.join("no/parent")).is_err());
    assert!(!project.0.join("copy").exists());
    #[cfg(unix)]
    {
        // A link that leads back inside, and one where the copy would go.
        std::os::unix::fs::symlink(project.0.join("src"), out.0.join("back")).unwrap();
        assert!(export_project(&project.0, &out.0.join("back/copy")).is_err());
        std::os::unix::fs::symlink(out.0.join("nowhere"), out.0.join("dangling")).unwrap();
        assert!(export_project(&project.0, &out.0.join("dangling")).is_err());
        assert!(out.0.join("dangling").symlink_metadata().is_ok());

        use std::os::unix::fs::PermissionsExt;
        let locked = project.write("src/locked", "x");
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o0)).unwrap();
        // Root reads it anyway.
        if std::fs::File::open(&locked).is_err() {
            assert!(export_plan(&project.0).is_err());
            assert!(export_project(&project.0, &out.0.join("partial")).is_err());
            assert!(!out.0.join("partial").exists());
        }
    }
}

fn tidy(root: &Path) -> (TaskState, String) {
    let tasks = TaskManager::default();
    let task = tasks
        .start("id", "fixture", root, TaskKind::Tidy)
        .expect("tidy starts");
    let started = Instant::now();
    loop {
        let now = tasks.list().into_iter().find(|t| t.id == task.id).unwrap();
        if now.state != TaskState::Running {
            let lines: Vec<String> = now.lines.into_iter().collect();
            return (now.state, lines.join("\n"));
        }
        assert!(started.elapsed() < Duration::from_secs(60));
        std::thread::sleep(Duration::from_millis(30));
    }
}

#[test]
fn tidying_removes_nothing_kept_and_runs_nothing_the_repository_names() {
    let plain = Fixture::new("tidy-plain");
    assert!(plan_task(&plain.0, TaskKind::Tidy).unwrap().is_empty());

    let remote = Fixture::new("tidy-remote");
    git(&remote.0, &["init", "-q", "--bare"]);
    let project = Fixture::new("tidy");
    project.write("a", "a");
    git(&project.0, &["init", "-q"]);
    git(&project.0, &["add", "a"]);
    git(&project.0, &["commit", "-qm", "a"]);
    let url = remote.0.to_string_lossy().into_owned();
    git(&project.0, &["remote", "add", "origin", &url]);
    git(&project.0, &["push", "-q", "origin", "main", "main:gone"]);
    git(&remote.0, &["branch", "-D", "gone"]);
    // An object nothing refers to, which the repository asks to have thrown away.
    let loose = project.write("loose", "kept for two weeks");
    let object = git(&project.0, &["hash-object", "-w", "loose"]);
    std::fs::remove_file(loose).unwrap();
    git(&project.0, &["config", "gc.pruneExpire", "now"]);
    // A remote set up to mirror into local branches, where pruning would delete them.
    git(&project.0, &["branch", "only-here"]);
    git(
        &project.0,
        &[
            "config",
            "remote.origin.fetch",
            "+refs/heads/*:refs/heads/*",
        ],
    );

    let commands: Vec<String> = plan_task(&project.0, TaskKind::Tidy)
        .unwrap()
        .into_iter()
        .map(|step| step.command)
        .collect();
    assert_eq!(commands, ["git gc"]);

    let marker = project.0.join("ran");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for hook in ["pre-auto-gc", "reference-transaction"] {
            let path = project.write(
                &format!(".git/hooks/{hook}"),
                &format!("#!/bin/sh\ntouch '{}'\n", marker.display()),
            );
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
    let (state, output) = tidy(&project.0);
    assert_eq!(state, TaskState::Done, "{output}");
    assert!(!marker.exists(), "a hook ran");
    git(&project.0, &["cat-file", "-e", &object]);
    let branches = git(&project.0, &["branch"]);
    assert!(branches.contains("only-here"), "{branches}");

    let command = format!("touch '{}'", marker.display());
    git(&project.0, &["config", "gc.recentObjectsHook", &command]);
    let (state, output) = tidy(&project.0);
    assert_eq!(state, TaskState::Failed);
    assert!(output.contains("gc.recentobjectshook"), "{output}");
    assert!(!marker.exists(), "the configured command ran");
}

#[test]
fn copies_leave_out_environment_files_and_logins_however_they_are_named() {
    let project = Fixture::new("export-names");
    let kept = [".env.example", "env.d.ts", "src.txt"];
    let left = [
        ".env-production",
        ".env_backup",
        "env.production",
        ".kube/config",
        ".cargo/credentials.toml",
        "client_secret_123.json",
        ".vault-token",
        ".claude/settings.local.json",
        ".NPMRC",
        "Secrets.json",
        "data/app.db-wal",
        "data/app.sqlite3-shm",
        "data/x.sqlite-journal",
        "data/app.sqlite.1",
        "data/x.db3",
        "vault.kdbx",
    ];
    for name in kept.iter().chain(&left) {
        project.write(name, "x");
    }
    let plan = kazorbit_core::export_plan(&project.0).unwrap();
    assert_eq!(plan.files, kept.len(), "{:?}", plan.left_out);
}

#[test]
fn a_file_too_large_to_scan_is_said_to_be_skipped() {
    let project = Fixture::new("scan-large");
    project.write("dump.sql", &"x".repeat(1_100_000));
    let scan = kazorbit_core::security_scan(&project.0).unwrap();
    assert_eq!((scan.skipped, scan.scanned), (1, 0));
}
