//! What Windows does differently: script wrappers, job objects, ports, paths,
//! and the features that say they are not available yet.
//!
//! The services here are this test binary again, told what to do by a `role`
//! file in the folder it starts in, so nothing else needs to be installed.
#![cfg(windows)]

use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use kazorbit_core::{
    canonicalize, capture_process_identity, create_archive, verify_process_identity, Catalog,
    ReadinessCheck, Run, RunKind, RunRequest, RunState, ServiceHealth, ServiceManager, ServiceSpec,
    TaskKind, TaskManager, TaskState,
};

const HELPER: [&str; 3] = ["--exact", "helper_process", "--nocapture"];

#[test]
fn helper_process() {
    let Ok(role) = std::fs::read_to_string("role") else {
        return;
    };
    let mut words = role.split_whitespace();
    match words.next() {
        Some("parent") => {
            let mut child = Command::new(std::env::current_exe().unwrap())
                .args(HELPER)
                .current_dir("child")
                .stdout(Stdio::null())
                .spawn()
                .unwrap();
            std::fs::write("child.pid", child.id().to_string()).unwrap();
            println!("parent is up");
            let _ = child.wait();
        }
        Some("listen") => {
            let port: u16 = words.next().unwrap().parse().unwrap();
            let _server = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).unwrap();
            std::thread::sleep(Duration::from_secs(60));
        }
        _ => {}
    }
}

struct Fixture(PathBuf);

impl Fixture {
    fn new(name: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let path = std::env::temp_dir().join(format!(
            "kazorbit-windows-{name}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(canonicalize(path).unwrap())
    }

    fn write(&self, name: &str, content: &str) {
        let path = self.0.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }

    fn service(&self, id: &str, executable: &str, args: &[&str]) -> ServiceSpec {
        ServiceSpec {
            id: id.into(),
            executable: executable.into(),
            args: args.iter().map(|arg| (*arg).into()).collect(),
            cwd: self.0.to_string_lossy().into_owned(),
            ..ServiceSpec::default()
        }
    }

    fn request(&self, services: Vec<ServiceSpec>) -> RunRequest {
        RunRequest {
            project_id: "p".into(),
            kind: RunKind::Profile,
            name: "Develop".into(),
            profile_id: Some("profile".into()),
            project_root: self.0.to_string_lossy().into_owned(),
            services,
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run(manager: &ServiceManager) -> Run {
    manager.list_runs().into_iter().next().expect("a run")
}

fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn free_port() -> u16 {
    TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

#[test]
fn a_folder_is_named_without_the_extended_length_prefix() {
    let root = Fixture::new("paths");
    root.write("project/package.json", "{}");
    let mut catalog = Catalog::open(&root.0.join("catalog.sqlite")).unwrap();
    let project = catalog.add_folder(&root.0.join("project")).unwrap();
    assert!(!project.root.starts_with(r"\\?\"), "{}", project.root);
}

#[test]
fn a_batch_wrapper_is_found_without_its_extension_and_logged() {
    let root = Fixture::new("wrapper");
    // The same shape as npm or gradlew.
    root.write(
        "dev.cmd",
        "@echo off\r\necho wrapper ran %1\r\nping -n 30 127.0.0.1 >nul\r\n",
    );
    let manager = ServiceManager::default();
    manager
        .launch(root.request(vec![root.service("web", "./dev", &["hello"])]))
        .unwrap();
    wait_until("the wrapper's line", || {
        run(&manager).services[0]
            .logs
            .join("\n")
            .contains("wrapper ran hello")
    });
    manager.stop("p", RunKind::Profile).unwrap();
}

#[test]
fn stopping_a_service_ends_everything_it_started() {
    let root = Fixture::new("tree");
    let port = free_port();
    root.write("role", "parent");
    root.write("child/role", &format!("listen {port}"));
    let helper = std::env::current_exe().unwrap();
    let mut spec = root.service("web", &helper.to_string_lossy(), &HELPER);
    // Readiness passes only if the listener belongs to this service's tree.
    spec.port = Some(port);
    spec.readiness = Some(ReadinessCheck {
        host: "127.0.0.1".into(),
        port,
        timeout_ms: 20_000,
    });
    let manager = ServiceManager::default();
    manager.launch(root.request(vec![spec])).unwrap();
    assert_eq!(run(&manager).services[0].health, ServiceHealth::Ready);

    let child: u32 = std::fs::read_to_string(root.0.join("child.pid"))
        .unwrap()
        .parse()
        .unwrap();
    let identity = capture_process_identity(child, &helper).expect("the grandchild");
    assert!(verify_process_identity(&identity));
    let mut stale = identity.clone();
    stale.start_token = "stale".into();
    assert!(!verify_process_identity(&stale));

    manager.stop("p", RunKind::Profile).unwrap();
    wait_until("the grandchild to end", || {
        !verify_process_identity(&identity)
    });
    assert_eq!(run(&manager).state, RunState::Stopped);
}

#[test]
fn a_shell_is_refused_under_any_spelling() {
    let root = Fixture::new("shell");
    let manager = ServiceManager::default();
    for name in ["cmd", "cmd.exe", "PowerShell.EXE", "pwsh", "wsl.exe"] {
        let request = root.request(vec![root.service("web", name, &["/c", "echo"])]);
        assert!(manager.launch(request).is_err(), "{name}");
    }
    assert!(manager.list_runs().is_empty());
}

#[test]
fn backups_say_that_they_are_not_available() {
    let root = Fixture::new("backup");
    root.write("project/a", "x");
    let error = create_archive(
        &root.0.join("project"),
        &root.0.join("backup"),
        "p",
        "active",
    )
    .unwrap_err();
    assert!(
        error.to_string().contains("not available on Windows"),
        "{error}"
    );
    assert!(!Path::new(&root.0.join("backup")).exists());
}

/// The checks before a sync compare folders, which Windows spells several ways.
#[test]
fn an_ordinary_repository_can_still_be_fetched_and_pulled() {
    let fixture = Fixture::new("sync");
    let git = |folder: &Path, args: &[&str]| {
        let status = Command::new("git")
            .args([
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@localhost",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .current_dir(folder)
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?}");
    };
    fixture.write("origin/a.txt", "one");
    let origin = fixture.0.join("origin");
    git(&origin, &["init", "-q", "-b", "main"]);
    git(&origin, &["add", "-A"]);
    git(&origin, &["commit", "-qm", "one"]);
    git(&fixture.0, &["clone", "-q", "origin", "clone"]);
    let clone = fixture.0.join("clone");

    let manager = TaskManager::default();
    for kind in [TaskKind::Fetch, TaskKind::Pull] {
        let started = manager.start("p", "Project", &clone, kind).unwrap();
        let mut finished = None;
        wait_until("the sync to finish", || {
            finished = manager
                .list()
                .into_iter()
                .find(|task| task.id == started.id && task.state != TaskState::Running);
            finished.is_some()
        });
        let task = finished.unwrap();
        assert_eq!(task.state, TaskState::Done, "{kind:?}: {:?}", task.lines);
    }
}
