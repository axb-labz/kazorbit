// Built on shell scripts; tests/windows.rs covers Windows.
#![cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use kazorbit_core::{
    capture_process_identity, validate_service_dependencies, verify_process_identity, CommandSpec,
    ReadinessCheck, Run, RunKind, RunRequest, RunState, ServiceHealth, ServiceManager, ServiceSpec,
};

struct Fixture(PathBuf);

impl Fixture {
    fn new(name: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let path = std::env::temp_dir().join(format!(
            "kazorbit-supervision-{name}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(std::fs::canonicalize(path).unwrap())
    }

    fn script(&self, name: &str, body: &str) -> String {
        let path = self.0.join(name);
        std::fs::write(&path, body).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        format!("./{name}")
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

    fn request(&self, project: &str, services: Vec<ServiceSpec>) -> RunRequest {
        RunRequest {
            project_id: project.into(),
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

fn run(manager: &ServiceManager, project: &str) -> Run {
    manager
        .list_runs()
        .into_iter()
        .find(|run| run.project_id == project)
        .expect("run is listed")
}

fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn free_port() -> u16 {
    std::net::TcpListener::bind(("127.0.0.1", 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// Running, not merely a zombie awaiting its parent.
#[cfg(target_os = "macos")]
fn alive(pid: u32) -> bool {
    let output = std::process::Command::new("ps")
        .args(["-o", "state=", "-p", &pid.to_string()])
        .output()
        .unwrap();
    let state = String::from_utf8_lossy(&output.stdout);
    output.status.success() && !state.trim_start().starts_with('Z')
}

/// Running, not merely a zombie awaiting its parent.
#[cfg(not(target_os = "macos"))]
fn alive(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| {
        stat.rsplit(')')
            .next()
            .is_some_and(|rest| !rest.trim_start().starts_with('Z'))
    })
}

fn pid_in(path: &Path) -> u32 {
    wait_until("a pid file", || {
        std::fs::read_to_string(path).is_ok_and(|text| text.trim().parse::<u32>().is_ok())
    });
    std::fs::read_to_string(path)
        .unwrap()
        .trim()
        .parse()
        .unwrap()
}

fn listener(port: u16) -> String {
    format!(
        "import socket,time; s=socket.socket(); s.bind(('127.0.0.1', {port})); s.listen(); time.sleep(30)"
    )
}

fn ready_on(mut spec: ServiceSpec, port: u16) -> ServiceSpec {
    spec.port = Some(port);
    spec.readiness = Some(ReadinessCheck {
        host: "127.0.0.1".into(),
        port,
        timeout_ms: 8_000,
    });
    spec
}

#[test]
fn a_localhost_check_finds_a_server_that_only_listens_on_ipv6() {
    let root = Fixture::new("localhost-v6");
    let manager = ServiceManager::default();
    let port = free_port();
    let server = format!(
        "import socket,time; s=socket.socket(socket.AF_INET6); s.bind(('::1', {port})); s.listen(); time.sleep(30)"
    );
    let mut spec = ready_on(root.service("web", "python3", &["-c", &server]), port);
    spec.readiness.as_mut().unwrap().host = "localhost".into();

    manager.launch(root.request("p", vec![spec])).unwrap();

    assert_eq!(run(&manager, "p").services[0].health, ServiceHealth::Ready);
}

#[test]
fn dependency_validation_rejects_cycles_and_unknown_dependencies() {
    let root = Fixture::new("dag");
    let mut a = root.service("api", "sleep", &["5"]);
    let mut b = root.service("web", "sleep", &["5"]);
    a.depends_on = vec!["web".into()];
    b.depends_on = vec!["api".into()];
    assert!(validate_service_dependencies(&[a.clone(), b.clone()]).is_err());
    b.depends_on = vec!["missing".into()];
    assert!(validate_service_dependencies(&[a, b]).is_err());
}

#[test]
fn printing_without_env_refs_is_captured_and_exit_zero_is_completion() {
    let root = Fixture::new("exit-zero");
    let manager = ServiceManager::default();
    let spec = root.service("job", "printf", &["hello from the job\\n"]);
    assert!(spec.env_refs.is_empty());
    manager.launch(root.request("p", vec![spec])).unwrap();

    wait_until("the job to finish", || {
        run(&manager, "p").state == RunState::Exited
    });
    wait_until("its output", || {
        run(&manager, "p").services[0]
            .logs
            .iter()
            .any(|line| line.contains("hello from the job"))
    });
    assert_eq!(
        run(&manager, "p").services[0].health,
        ServiceHealth::Completed
    );
}

#[test]
fn a_non_zero_exit_is_a_failure() {
    let root = Fixture::new("crash");
    let manager = ServiceManager::default();
    let spec = root.service("crash", "python3", &["-c", "raise SystemExit(7)"]);
    manager.launch(root.request("p", vec![spec])).unwrap();
    wait_until("the crash", || run(&manager, "p").state == RunState::Failed);
    let service = &run(&manager, "p").services[0];
    assert!(service.message.as_deref().unwrap().contains('7'));
}

#[test]
fn script_wrappers_launch_with_a_usable_environment() {
    let root = Fixture::new("wrapper");
    // The same shape as npm, pnpm or gradlew: a script run by an interpreter.
    let dev = root.script(
        "dev",
        "#!/usr/bin/env sh\necho \"home=$HOME user-path=${PATH:+set}\"\nexec sleep 30\n",
    );
    let manager = ServiceManager::default();
    let started = manager
        .launch(root.request("p", vec![root.service("web", &dev, &[])]))
        .unwrap();
    assert_eq!(started.state, RunState::Running);
    let pid = started.services[0].pid.unwrap();
    let home = std::env::var("HOME").unwrap();
    wait_until("the environment line", || {
        run(&manager, "p").services[0]
            .logs
            .iter()
            .any(|line| line == &format!("home={home} user-path=set"))
    });
    manager.stop("p", RunKind::Profile).unwrap();
    assert!(!alive(pid));
}

#[test]
fn stopping_reaches_grandchildren_and_shutdown_and_drop_leave_nothing_running() {
    let root = Fixture::new("tree");
    let tree = root.script("tree", "#!/bin/sh\nsleep 30 &\necho $! > \"$1\"\nwait\n");
    let manager = ServiceManager::default();
    for (project, file) in [("stop", "a"), ("shutdown", "b")] {
        manager
            .launch(root.request(project, vec![root.service("web", &tree, &[file])]))
            .unwrap();
    }
    let first = pid_in(&root.0.join("a"));
    let second = pid_in(&root.0.join("b"));

    manager.stop("stop", RunKind::Profile).unwrap();
    wait_until("the grandchild to stop", || !alive(first));
    assert!(alive(second), "another project's service was stopped");

    manager.shutdown();
    wait_until("shutdown to stop everything", || !alive(second));
    assert!(manager
        .launch(root.request("late", vec![root.service("web", &tree, &["c"])]))
        .is_err());

    let dropped = ServiceManager::default();
    dropped
        .launch(root.request("drop", vec![root.service("web", &tree, &["d"])]))
        .unwrap();
    let third = pid_in(&root.0.join("d"));
    drop(dropped);
    wait_until("drop to stop everything", || !alive(third));
}

#[test]
fn readiness_accepts_a_listener_owned_by_a_child_process() {
    let root = Fixture::new("child-ready");
    let port = free_port();
    let wrapper = root.script(
        "serve",
        &format!("#!/bin/sh\npython3 -c \"{}\"\necho done\n", listener(port)),
    );
    let manager = ServiceManager::default();
    let started = manager
        .launch(root.request(
            "p",
            vec![ready_on(root.service("web", &wrapper, &[]), port)],
        ))
        .unwrap();
    assert_eq!(started.services[0].health, ServiceHealth::Ready);
    manager.stop("p", RunKind::Profile).unwrap();
    wait_until("the port to be released", || {
        std::net::TcpListener::bind(("127.0.0.1", port)).is_ok()
    });
}

#[test]
fn an_occupied_port_is_refused_without_touching_its_owner() {
    let root = Fixture::new("occupied");
    let owner = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = owner.local_addr().unwrap().port();
    let manager = ServiceManager::default();

    let mut undeclared = root.service("web", "sleep", &["30"]);
    undeclared.readiness = Some(ReadinessCheck {
        host: "127.0.0.1".into(),
        port,
        timeout_ms: 100,
    });
    let error = manager
        .launch(root.request("p", vec![undeclared]))
        .unwrap_err();
    assert!(error.to_string().contains("service.port"), "{error}");

    let error = manager
        .launch(root.request(
            "p",
            vec![ready_on(root.service("web", "sleep", &["30"]), port)],
        ))
        .unwrap_err();
    assert!(error.to_string().contains("already in use"), "{error}");
    assert!(manager.list_runs().is_empty());
    assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_ok());
}

#[test]
fn a_failed_start_stops_earlier_services_and_stays_listed_with_its_logs() {
    let root = Fixture::new("rollback");
    let first = root.script("first", "#!/bin/sh\necho $$ > first.pid\nexec sleep 30\n");
    let broken = root.script("broken", "#!/bin/sh\necho configuration missing\nexit 3\n");
    let mut second = ready_on(root.service("second", &broken, &[]), free_port());
    second.depends_on = vec!["first".into()];
    let manager = ServiceManager::default();

    assert!(manager
        .launch(root.request("p", vec![root.service("first", &first, &[]), second]))
        .is_err());

    let pid = pid_in(&root.0.join("first.pid"));
    wait_until("the first service to stop", || !alive(pid));
    let failed = run(&manager, "p");
    assert_eq!(failed.state, RunState::Failed);
    assert!(failed.services.iter().any(|service| service
        .logs
        .iter()
        .any(|line| line.contains("configuration missing"))));
}

#[test]
fn status_answers_while_a_start_is_waiting_and_the_start_can_be_canceled() {
    let root = Fixture::new("cancel");
    let manager = Arc::new(ServiceManager::default());
    let request = root.request(
        "p",
        vec![ready_on(
            root.service("waiting", "sleep", &["30"]),
            free_port(),
        )],
    );
    let starter = {
        let manager = Arc::clone(&manager);
        std::thread::spawn(move || manager.launch(request))
    };
    wait_until("the start to be listed", || {
        manager
            .list_runs()
            .iter()
            .any(|run| run.state == RunState::Starting && run.services[0].pid.is_some())
    });
    let began = Instant::now();
    let pid = run(&manager, "p").services[0].pid.unwrap();
    assert!(began.elapsed() < Duration::from_secs(1));

    assert!(manager.cancel_start("p"));
    let error = starter.join().unwrap().unwrap_err();
    assert!(error.to_string().contains("service startup canceled"));
    wait_until("the canceled service to stop", || !alive(pid));
    assert_eq!(run(&manager, "p").state, RunState::Stopped);
}

#[test]
fn projects_run_side_by_side_each_with_one_profile_and_one_script() {
    let root = Fixture::new("concurrent");
    let manager = ServiceManager::default();
    let spec = || vec![root.service("web", "sleep", &["30"])];
    manager.launch(root.request("a", spec())).unwrap();
    manager.launch(root.request("b", spec())).unwrap();
    let error = manager.launch(root.request("a", spec())).unwrap_err();
    assert!(error.to_string().contains("already running"), "{error}");

    let mut script = root.request("a", spec());
    script.kind = RunKind::Script;
    script.profile_id = None;
    manager.launch(script).unwrap();
    assert_eq!(manager.list_runs().len(), 3);

    manager.stop("a", RunKind::Profile).unwrap();
    let states: Vec<_> = manager
        .list_runs()
        .into_iter()
        .map(|run| (run.project_id, run.kind, run.state))
        .collect();
    assert!(states.contains(&("a".into(), RunKind::Profile, RunState::Stopped)));
    assert!(states.contains(&("a".into(), RunKind::Script, RunState::Running)));
    assert!(states.contains(&("b".into(), RunKind::Profile, RunState::Running)));
}

#[test]
fn one_service_can_be_stopped_and_restarted_on_its_own() {
    let root = Fixture::new("single");
    let manager = ServiceManager::default();
    manager
        .launch(root.request(
            "p",
            vec![
                root.service("web", "sleep", &["30"]),
                root.service("worker", "sleep", &["30"]),
            ],
        ))
        .unwrap();
    let pid = |id: &str| {
        run(&manager, "p")
            .services
            .into_iter()
            .find(|service| service.id == id)
            .unwrap()
            .pid
    };
    let (web, worker) = (pid("web").unwrap(), pid("worker").unwrap());

    manager.stop_service("p", "web").unwrap();
    assert!(!alive(web));
    assert!(alive(worker));
    manager.restart_service("p", "web").unwrap();
    assert!(alive(pid("web").unwrap()));
    assert_ne!(pid("web").unwrap(), web);
    assert_eq!(pid("worker"), Some(worker));
}

#[test]
fn logs_are_redacted_and_bounded() {
    let root = Fixture::new("logs");
    std::env::set_var("KAZORBIT_TEST_SECRET", "canary-secret");
    let mut spec = root.service(
        "logger",
        "python3",
        &[
            "-c",
            "import os; print(os.environ['KAZORBIT_TEST_SECRET']); print('x'*1000000); [print(i) for i in range(500)]",
        ],
    );
    spec.env_refs = vec!["KAZORBIT_TEST_SECRET".into()];
    let manager = ServiceManager::default();
    manager.launch(root.request("p", vec![spec])).unwrap();
    wait_until("the output", || {
        run(&manager, "p").services[0]
            .logs
            .iter()
            .any(|line| line == "499")
    });
    let logs = run(&manager, "p").services[0].logs.clone();
    assert!(!logs.join("\n").contains("canary-secret"));
    assert!(logs.len() <= 200);
    assert!(logs.iter().all(|line| line.chars().count() <= 4096));
    std::env::remove_var("KAZORBIT_TEST_SECRET");
}

#[test]
fn multiline_secret_is_redacted_across_reads_and_preserves_ordinary_logs() {
    let root = Fixture::new("multiline-logs");
    let secret_name = "KAZORBIT_TEST_MULTILINE_SECRET";
    let secret = format!(
        "KAZORBIT_MULTILINE_SECRET_START\n{}\nKAZORBIT_MULTILINE_SECRET_END",
        "long-secret-fragment-".repeat(700)
    );
    std::env::set_var(secret_name, &secret);
    let mut spec = root.service(
        "logger",
        "python3",
        &[
            "-c",
            "import os,sys,time; value=os.environ['KAZORBIT_TEST_MULTILINE_SECRET']; [ (sys.stdout.write(value[i:i+97]), sys.stdout.flush(), time.sleep(.001)) for i in range(0,len(value),97) ]; print(); print('ordinary-log-preserved')",
        ],
    );
    spec.env_refs = vec![secret_name.into()];
    let manager = ServiceManager::default();
    manager.launch(root.request("p", vec![spec])).unwrap();
    wait_until("the ordinary line", || {
        run(&manager, "p").services[0]
            .logs
            .join("\n")
            .contains("ordinary-log-preserved")
    });
    let logs = run(&manager, "p").services[0].logs.join("\n");
    assert!(!logs.contains("KAZORBIT_MULTILINE_SECRET_START"));
    assert!(!logs.contains("long-secret-fragment-"));
    assert!(!logs.contains("KAZORBIT_MULTILINE_SECRET_END"));
    std::env::remove_var(secret_name);
}

#[test]
fn a_restarted_app_reattaches_only_to_verified_processes() {
    let root = Fixture::new("recovery");
    let first = ServiceManager::default();
    first
        .launch(root.request("p", vec![root.service("web", "sleep", &["30"])]))
        .unwrap();
    let snapshot = first.snapshots().remove(0);
    let pid = snapshot.identities[0].1.pid;
    assert!(verify_process_identity(&snapshot.identities[0].1));
    assert!(snapshot.owner.is_some());

    // While the owning app is alive, a second instance leaves its runs alone.
    let second = ServiceManager::default();
    assert!(!second.recover(&snapshot));

    let mut stale = snapshot.clone();
    stale.owner = None;
    stale.identities[0].1.start_token = "stale".into();
    assert!(!second.recover(&stale));
    assert!(second.list_runs().is_empty());

    let mut orphaned = snapshot.clone();
    orphaned.owner = None;
    assert!(second.recover(&orphaned));
    assert_eq!(run(&second, "p").state, RunState::Running);
    second.stop("p", RunKind::Profile).unwrap();
    wait_until("the recovered service to stop", || !alive(pid));
}

#[test]
fn process_identity_requires_matching_executable_and_start_token() {
    let mut child = std::process::Command::new("sleep")
        .arg("5")
        .spawn()
        .unwrap();
    let sleep = if cfg!(target_os = "macos") {
        "/bin/sleep"
    } else {
        "/usr/bin/sleep"
    };
    let executable = std::fs::canonicalize(sleep).unwrap();
    // For a moment after it starts, the system may not say what a process is running.
    let mut identity = None;
    wait_until("the fixture's identity", || {
        identity = capture_process_identity(child.id(), &executable);
        identity.is_some()
    });
    let identity = identity.unwrap();
    assert!(verify_process_identity(&identity));
    let mut wrong = identity.clone();
    wrong.start_token = "stale".into();
    assert!(!verify_process_identity(&wrong));
    child.kill().unwrap();
    child.wait().unwrap();
    assert!(!verify_process_identity(&identity));
}

#[test]
fn stopping_without_an_owned_service_does_not_touch_another_process() {
    let manager = ServiceManager::default();
    let mut other = std::process::Command::new("sleep")
        .arg("5")
        .spawn()
        .unwrap();
    assert!(manager.stop("p", RunKind::Profile).unwrap().is_none());
    assert!(other.try_wait().unwrap().is_none());
    other.kill().unwrap();
    other.wait().unwrap();
}

#[test]
fn cleanup_is_told_about_running_services_and_blocks_new_ones() {
    let root = Fixture::new("guard");
    let manager = ServiceManager::default();
    let request = root.request("p", vec![root.service("web", "sleep", &["30"])]);
    manager
        .with_cleanup_guard(&root.0, |active| {
            assert!(!active);
            let error = manager.launch(request.clone()).unwrap_err();
            assert!(error.to_string().contains("cleanup"), "{error}");
            Ok(())
        })
        .unwrap();
    manager.launch(request).unwrap();
    manager
        .with_cleanup_guard(&root.0, |active| {
            assert!(active);
            Ok(())
        })
        .unwrap();
    // Moved while it runs, with a link left behind.
    #[cfg(unix)]
    {
        let moved = root.0.with_extension("moved");
        std::fs::rename(&root.0, &moved).unwrap();
        std::os::unix::fs::symlink(&moved, &root.0).unwrap();
        let guarded = manager.with_cleanup_guard(&moved, Ok);
        std::fs::remove_file(&root.0).unwrap();
        std::fs::rename(&moved, &root.0).unwrap();
        assert!(guarded.unwrap());
    }
}

#[test]
fn launch_rejects_cwd_retargeted_outside_project_without_spawning() {
    let root = Fixture::new("cwd-containment");
    let project = root.0.join("project");
    let service_dir = project.join("service");
    let outside = root.0.join("outside");
    let marker = outside.join("spawned");
    std::fs::create_dir_all(&service_dir).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    let mut spec = root.service(
        "escaped",
        "python3",
        &["-c", &format!("open({:?}, 'w').write('spawned')", marker)],
    );
    spec.cwd = service_dir.to_string_lossy().into_owned();
    let mut request = root.request("p", vec![spec]);
    request.project_root = project.to_string_lossy().into_owned();
    std::fs::remove_dir(&service_dir).unwrap();
    std::os::unix::fs::symlink(&outside, &service_dir).unwrap();

    let manager = ServiceManager::default();
    let error = manager.launch(request).unwrap_err();
    assert!(error.to_string().contains("project root"), "{error}");
    std::thread::sleep(Duration::from_millis(100));
    assert!(!marker.exists());
    assert!(manager.list_runs().is_empty());
}

#[test]
fn profiles_persist_and_reload_without_running_commands() {
    let root = Fixture::new("profile-persistence");
    let project_root = root.0.join("project");
    std::fs::create_dir_all(&project_root).unwrap();
    let mut catalog = kazorbit_core::Catalog::open(&root.0.join("catalog.sqlite")).unwrap();
    let project = catalog.add_folder(&project_root).unwrap();
    let service = |id: &str| {
        let mut spec = root.service(id, "sleep", &["30"]);
        spec.cwd = project_root.to_string_lossy().into_owned();
        spec
    };
    let saved = catalog
        .save_service_profile(
            &project.id,
            None,
            "Develop",
            &[service("api"), service("web")],
        )
        .unwrap();
    let profiles = catalog.list_service_profiles(&project.id).unwrap();
    assert_eq!(profiles.len(), 1);
    assert_eq!(profiles[0].id, saved.id);
    assert_eq!(profiles[0].project_id, project.id);
    assert_eq!(profiles[0].name, "Develop");
    let reloaded = catalog.get_service_profile(&saved.id).unwrap().unwrap();
    assert_eq!(reloaded.services[0].id, "api");
    assert_eq!(reloaded.services[1].id, "web");

    // A second new profile may not silently replace the first.
    let error = catalog
        .save_service_profile(&project.id, None, "Develop", &[service("other")])
        .unwrap_err();
    assert!(error.to_string().contains("name"), "{error}");
    assert_eq!(
        catalog
            .get_service_profile(&saved.id)
            .unwrap()
            .unwrap()
            .services
            .len(),
        2
    );
}

#[test]
fn run_snapshots_round_trip_and_are_reported_to_read_only_clients() {
    let root = Fixture::new("snapshots");
    let project_root = root.0.join("project");
    std::fs::create_dir_all(&project_root).unwrap();
    let database = root.0.join("catalog.sqlite");
    let mut catalog = kazorbit_core::Catalog::open(&database).unwrap();
    let project = catalog.add_folder(&project_root).unwrap();
    let mut spec = root.service(
        "web",
        "python3",
        &["-u", "-c", "print('serving'); __import__('time').sleep(30)"],
    );
    spec.cwd = project_root.to_string_lossy().into_owned();
    let mut request = root.request(&project.id, vec![spec]);
    request.project_root = project_root.to_string_lossy().into_owned();
    let manager = ServiceManager::default();
    manager.launch(request).unwrap();
    wait_until("output", || {
        run(&manager, &project.id).services[0]
            .logs
            .iter()
            .any(|line| line == "serving")
    });

    catalog.save_run_snapshots(&manager.snapshots()).unwrap();
    let loaded = catalog.load_run_snapshots().unwrap();
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].0, manager.snapshots()[0]);

    let reader = kazorbit_core::Catalog::open_read_only(&database).unwrap();
    let status = reader
        .service_status_snapshot_for_project(&project.id)
        .unwrap();
    assert_eq!(status.state, "running");
    assert_eq!(status.services[0].id, "web");
    assert!(status.services[0].logs.iter().any(|line| line == "serving"));
}

/// A stand-in for `ddev start` and `ddev stop`.
fn container_tool(root: &Fixture, start: &str, stop: &str) -> ServiceSpec {
    ServiceSpec {
        stop: Some(CommandSpec {
            executable: stop.into(),
            args: vec!["stopped".into()],
        }),
        background: true,
        ..root.service("site", start, &["started"])
    }
}

#[test]
fn a_start_command_that_finishes_stays_running_until_its_stop_command() {
    let root = Fixture::new("background");
    let manager = ServiceManager::default();
    let request = root.request("p", vec![container_tool(&root, "touch", "touch")]);
    let started = manager.launch(request).unwrap();
    assert_eq!(started.state, RunState::Running);
    assert_eq!(started.services[0].health, ServiceHealth::Ready);
    assert_eq!(started.services[0].pid, None);
    assert!(root.0.join("started").exists());
    assert!(!root.0.join("stopped").exists());

    let stopped = manager.stop("p", RunKind::Profile).unwrap().unwrap();
    assert_eq!(stopped.state, RunState::Stopped);
    assert!(root.0.join("stopped").exists());
    assert!(stopped.services[0]
        .logs
        .iter()
        .any(|line| line == "$ touch stopped"));
}

#[test]
fn a_failed_stop_command_leaves_the_service_running_and_says_so() {
    let root = Fixture::new("stop-fails");
    let manager = ServiceManager::default();
    let request = root.request("p", vec![container_tool(&root, "true", "false")]);
    manager.launch(request).unwrap();
    let after = manager.stop("p", RunKind::Profile).unwrap().unwrap();
    assert_eq!(after.state, RunState::Running);
    let message = after.services[0].message.clone().unwrap_or_default();
    assert!(message.contains("the stop command failed"), "{message}");
}

#[test]
fn a_failed_start_command_is_reported_and_nothing_is_stopped() {
    let root = Fixture::new("start-fails");
    let manager = ServiceManager::default();
    let request = root.request("p", vec![container_tool(&root, "false", "touch")]);
    let error = manager.launch(request).unwrap_err().to_string();
    assert!(error.contains("did not start"), "{error}");
    assert!(!root.0.join("stopped").exists());
    assert_eq!(run(&manager, "p").state, RunState::Failed);
}

#[test]
fn closing_leaves_container_projects_up_unless_asked_and_finds_them_again() {
    let root = Fixture::new("close");
    let manager = ServiceManager::default();
    let request = root.request("p", vec![container_tool(&root, "true", "touch")]);
    manager.launch(request).unwrap();
    manager.shutdown();
    assert!(!root.0.join("stopped").exists());

    // The next session, after the first one has gone.
    let mut snapshot = manager.snapshots().remove(0);
    snapshot.owner = None;
    let next = ServiceManager::default();
    assert!(next.recover(&snapshot));
    assert_eq!(run(&next, "p").state, RunState::Running);
    next.set_stop_background_on_exit(true);
    next.shutdown();
    assert!(root.0.join("stopped").exists());
}

#[test]
fn stop_commands_and_addresses_are_checked_before_saving_or_starting() {
    let root = Fixture::new("validation");
    let refused = |spec: ServiceSpec| {
        ServiceManager::default()
            .launch(root.request("p", vec![spec]))
            .unwrap_err()
            .to_string()
    };
    let mut spec = container_tool(&root, "true", "true");
    spec.stop = None;
    assert!(refused(spec).contains("needs a stop command"));

    let mut spec = container_tool(&root, "true", "true");
    spec.stop.as_mut().unwrap().args = vec!["delete".into()];
    assert!(refused(spec).contains("destructive"));

    let mut spec = container_tool(&root, "true", "true");
    spec.url = Some("https://example.com".into());
    assert!(refused(spec).contains("not an address on this computer"));
}

/// A stop command that takes a moment and records each time it runs.
fn slow_stop(root: &Fixture) -> ServiceSpec {
    let stop = root.script("down", "#!/bin/sh\nsleep 1\necho down >> stops\n");
    container_tool(root, "true", &stop)
}

fn stops(root: &Fixture) -> usize {
    std::fs::read_to_string(root.0.join("stops"))
        .map(|text| text.lines().count())
        .unwrap_or(0)
}

fn health(manager: &ServiceManager, project: &str) -> ServiceHealth {
    run(manager, project).services[0].health
}

#[test]
fn a_second_stop_waits_for_the_first_instead_of_reporting_early() {
    let root = Fixture::new("stop-twice");
    let manager = Arc::new(ServiceManager::default());
    manager
        .launch(root.request("p", vec![slow_stop(&root)]))
        .unwrap();
    let first = {
        let manager = manager.clone();
        std::thread::spawn(move || manager.stop("p", RunKind::Profile).unwrap())
    };
    wait_until("the stop to begin", || {
        health(&manager, "p") == ServiceHealth::Stopping
    });
    assert!(manager.restart_service("p", "site").is_err());
    let second = manager.stop("p", RunKind::Profile).unwrap().unwrap();
    assert_eq!(second.state, RunState::Stopped);
    assert_eq!(stops(&root), 1);
    first.join().unwrap();
}

#[test]
fn closing_waits_for_a_stop_already_under_way() {
    let root = Fixture::new("close-while-stopping");
    let manager = Arc::new(ServiceManager::default());
    manager
        .launch(root.request("p", vec![slow_stop(&root)]))
        .unwrap();
    let stopping = {
        let manager = manager.clone();
        std::thread::spawn(move || manager.stop_service("p", "site").unwrap())
    };
    wait_until("the stop to begin", || {
        health(&manager, "p") == ServiceHealth::Stopping
    });
    manager.shutdown();
    assert_eq!(stops(&root), 1);
    stopping.join().unwrap();
}

#[test]
fn stopping_during_a_start_keeps_a_stop_failure() {
    let root = Fixture::new("cancel-stop-fails");
    let up = root.script("up", "#!/bin/sh\ntouch begun\nexec sleep 30\n");
    let manager = Arc::new(ServiceManager::default());
    let request = root.request("p", vec![container_tool(&root, &up, "false")]);
    let starting = {
        let manager = manager.clone();
        std::thread::spawn(move || manager.launch(request))
    };
    wait_until("the start to begin", || root.0.join("begun").exists());
    manager.stop("p", RunKind::Profile).unwrap();
    assert!(starting.join().unwrap().is_err());
    assert_eq!(health(&manager, "p"), ServiceHealth::StopFailed);
}

#[test]
fn a_start_that_does_not_complete_leaves_an_earlier_container_project_up() {
    let root = Fixture::new("later-failure");
    let manager = ServiceManager::default();
    let mut web = ready_on(root.service("web", "false", &[]), free_port());
    web.depends_on = vec!["site".into()];
    let request = root.request("p", vec![container_tool(&root, "true", "touch"), web]);
    assert!(manager.launch(request).is_err());
    assert!(!root.0.join("stopped").exists());
    // The run failed as a whole, and one of its services is still up.
    let after = run(&manager, "p");
    assert_eq!(after.state, RunState::Failed);
    assert_eq!(after.services[0].state, RunState::Running);
    let message = after.message.unwrap_or_default();
    assert!(message.contains("Left running: site"), "{message}");

    manager.stop("p", RunKind::Profile).unwrap();
    assert!(root.0.join("stopped").exists());
}

#[test]
fn closing_during_a_start_does_not_stop_a_container_project_that_is_already_up() {
    let root = Fixture::new("close-while-starting");
    let manager = Arc::new(ServiceManager::default());
    let slow = root.script("web", "#!/bin/sh\ntouch begun\nexec sleep 30\n");
    let mut web = ready_on(root.service("web", &slow, &[]), free_port());
    web.depends_on = vec!["site".into()];
    let request = root.request("p", vec![container_tool(&root, "true", "touch"), web]);
    let starting = {
        let manager = manager.clone();
        std::thread::spawn(move || manager.launch(request))
    };
    wait_until("the second service", || root.0.join("begun").exists());
    manager.shutdown();
    assert!(starting.join().unwrap().is_err());
    assert!(!root.0.join("stopped").exists());
}

#[test]
fn a_container_start_that_failed_part_way_can_be_stopped() {
    let root = Fixture::new("failed-start-stop");
    let manager = ServiceManager::default();
    let request = root.request("p", vec![container_tool(&root, "false", "touch")]);
    assert!(manager.launch(request).is_err());
    manager.stop_service("p", "site").unwrap();
    assert!(root.0.join("stopped").exists());
}

#[test]
fn a_service_whose_stop_command_cannot_succeed_can_be_forgotten() {
    let root = Fixture::new("release");
    let manager = ServiceManager::default();
    manager
        .launch(root.request("p", vec![container_tool(&root, "true", "false")]))
        .unwrap();
    manager.stop("p", RunKind::Profile).unwrap();
    assert_eq!(health(&manager, "p"), ServiceHealth::StopFailed);

    let after = manager.release_service("p", "site").unwrap();
    assert_eq!(after.state, RunState::Stopped);
    assert!(manager.release_service("p", "site").is_err());
    let request = root.request("p", vec![container_tool(&root, "true", "true")]);
    assert!(manager.launch(request).is_ok());
}

#[test]
fn a_service_that_would_not_stop_is_not_forgotten() {
    let root = Fixture::new("forget");
    let manager = ServiceManager::default();
    manager
        .launch(root.request("p", vec![container_tool(&root, "true", "false")]))
        .unwrap();
    manager.stop("p", RunKind::Profile).unwrap();

    let left = manager.still_running("p").expect("still up");
    assert!(left.contains("the stop command failed"), "{left}");
    manager.forget_project("p");
    assert_eq!(run(&manager, "p").state, RunState::Running);

    manager.release_service("p", "site").unwrap();
    assert_eq!(manager.still_running("p"), None);
    manager.forget_project("p");
    assert!(manager.list_runs().is_empty());
}

#[test]
fn a_stop_command_that_fails_while_still_starting_keeps_the_service_listed() {
    let root = Fixture::new("stop-fails-starting");
    let start = root.script("start", "#!/bin/sh\nexec sleep 30\n");
    let stop = root.script("stop", "#!/bin/sh\nexit 1\n");
    let spec = ServiceSpec {
        background: true,
        stop: Some(kazorbit_core::CommandSpec {
            executable: stop,
            args: Vec::new(),
        }),
        ..root.service("stack", &start, &[])
    };
    let manager = ServiceManager::default();
    std::thread::scope(|scope| {
        let launching = scope.spawn(|| manager.launch(root.request("p", vec![spec])));
        wait_until("the start command is up", || {
            manager
                .list_runs()
                .iter()
                .any(|run| run.services[0].pid.is_some())
        });
        manager.stop("p", RunKind::Profile).unwrap();
        assert!(launching.join().unwrap().is_err());
    });
    assert!(
        manager.still_running("p").is_some(),
        "{:?}",
        run(&manager, "p")
    );
    manager.release_service("p", "stack").unwrap();
    assert!(manager.still_running("p").is_none());
}

#[test]
fn a_stop_that_arrives_during_a_restart_wins() {
    let root = Fixture::new("stop-beats-restart");
    let start = root.script("start", "#!/bin/sh\nexit 0\n");
    let stop = root.script("stop", "#!/bin/sh\ntouch stopping\nsleep 1\n");
    let spec = ServiceSpec {
        background: true,
        stop: Some(kazorbit_core::CommandSpec {
            executable: stop,
            args: Vec::new(),
        }),
        ..root.service("stack", &start, &[])
    };
    let manager = ServiceManager::default();
    manager
        .launch(root.request("p", vec![spec.clone()]))
        .unwrap();
    std::thread::scope(|scope| {
        let restarting = scope.spawn(|| manager.restart(root.request("p", vec![spec])));
        wait_until("the restart is stopping", || {
            root.0.join("stopping").exists()
        });
        manager.stop("p", RunKind::Profile).unwrap();
        assert!(restarting.join().unwrap().is_err());
    });
    assert!(
        manager.still_running("p").is_none(),
        "{:?}",
        run(&manager, "p")
    );
}

#[test]
fn a_stop_during_a_service_restart_is_not_reported_before_it_is_done() {
    let root = Fixture::new("stop-beats-service-restart");
    let port = free_port();
    // The second time it starts, it ignores a polite stop and never listens.
    let server = format!(
        "import os, signal, socket, time
if os.path.exists('second'):
    signal.signal(signal.SIGTERM, signal.SIG_IGN)
    open('writing', 'w').write(str(os.getpid()))
    os.rename('writing', 'pid')
    time.sleep(60)
open('second', 'w')
s = socket.socket()
s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
s.bind(('127.0.0.1', {port}))
s.listen()
time.sleep(60)
"
    );
    root.script("server.py", &server);
    let spec = ready_on(root.service("web", "python3", &["server.py"]), port);
    let manager = ServiceManager::default();
    manager.launch(root.request("p", vec![spec])).unwrap();
    std::thread::scope(|scope| {
        let restarting = scope.spawn(|| manager.restart_service("p", "web"));
        wait_until("the second start", || root.0.join("pid").exists());
        let pid = pid_in(&root.0.join("pid"));
        let stopping = scope.spawn(|| manager.stop("p", RunKind::Profile));
        assert!(restarting.join().unwrap().is_err());
        if alive(pid) {
            assert!(
                manager.still_running("p").is_some(),
                "{:?}",
                run(&manager, "p")
            );
        }
        manager.shutdown();
        assert!(!alive(pid), "left running after closing");
        let stopped = stopping.join().unwrap().unwrap().unwrap();
        assert_eq!(stopped.state, RunState::Stopped, "{stopped:?}");
    });
}

#[test]
fn a_service_stopped_while_it_restarts_is_stopped_not_failed() {
    let root = Fixture::new("stop-a-polite-restart");
    let port = free_port();
    // The second time it starts, it never listens.
    let server = format!(
        "import os, socket, time
if os.path.exists('second'):
    open('writing', 'w').write(str(os.getpid()))
    os.rename('writing', 'pid')
    time.sleep(60)
open('second', 'w')
s = socket.socket()
s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
s.bind(('127.0.0.1', {port}))
s.listen()
time.sleep(60)
"
    );
    root.script("server.py", &server);
    let spec = ready_on(root.service("web", "python3", &["server.py"]), port);
    let manager = ServiceManager::default();
    manager.launch(root.request("p", vec![spec])).unwrap();
    std::thread::scope(|scope| {
        let restarting = scope.spawn(|| manager.restart_service("p", "web"));
        wait_until("the second start", || root.0.join("pid").exists());
        manager.stop("p", RunKind::Profile).unwrap();
        assert!(restarting.join().unwrap().is_err());
    });
    let after = run(&manager, "p");
    assert_eq!(after.state, RunState::Stopped, "{after:?}");
    assert_eq!(after.message, None);
}

#[test]
fn a_redrawn_line_keeps_its_newest_text() {
    let root = Fixture::new("progress");
    let script = "import sys
for i in range(2001): sys.stdout.write('\\rbuilding %d of 2000' % i)
sys.stdout.write('\\rBUILD FINISHED\\nwindows line\\r\\n')";
    let manager = ServiceManager::default();
    let spec = root.service("build", "python3", &["-c", script]);
    manager.launch(root.request("p", vec![spec])).unwrap();
    wait_until("the output", || {
        run(&manager, "p").services[0].logs.len() == 2
    });
    assert_eq!(
        run(&manager, "p").services[0].logs,
        ["BUILD FINISHED", "windows line"]
    );
}
