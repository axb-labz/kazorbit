use super::*;
use std::fs;

fn fixture(files: &[(&str, &str)]) -> PathBuf {
    let root = std::env::temp_dir().join(crate::unique_id("tasks"));
    for (path, content) in files {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }
    crate::canonicalize(root).unwrap()
}

#[test]
fn steps_follow_each_folders_own_tool_and_lockfile() {
    let root = fixture(&[
        ("web/package.json", r#"{"dependencies":{"vite":"1"}}"#),
        ("web/pnpm-lock.yaml", ""),
        (
            "api/composer.json",
            r#"{"require":{"laravel/framework":"1"}}"#,
        ),
    ]);
    let commands = |kind| -> Vec<(String, String)> {
        plan_task(&root, kind)
            .unwrap()
            .into_iter()
            .map(|s| (s.folder, s.command))
            .collect()
    };
    let install = commands(TaskKind::Install);
    assert!(
        install.contains(&("web".into(), "pnpm install --no-frozen-lockfile".into())),
        "{install:?}"
    );
    assert!(install.contains(&("api".into(), "composer install --no-interaction".into())));
    // Without a composer.lock there is nothing to audit.
    assert_eq!(
        commands(TaskKind::Audit),
        [(
            "web".into(),
            "pnpm audit --json --config.ignore-pnpmfile=true".into()
        )]
    );
    assert!(commands(TaskKind::Push)[0].1.ends_with("push"));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn reports_are_read_from_each_tool() {
    let npm = r#"{"vulnerabilities":{"lodash":{"severity":"high","range":"<4.17.21",
        "via":[{"title":"Prototype pollution"}],"fixAvailable":true}},"metadata":{}}"#;
    let found = read_report("npm", TaskKind::Audit, npm, "web").unwrap();
    assert_eq!(found[0].name, "lodash");
    assert_eq!(
        found[0].note.as_deref(),
        Some("Prototype pollution. A fix is available")
    );

    let outdated = r#"{"react":{"current":"18.2.0","wanted":"18.3.1","latest":"19.1.0"}}"#;
    let found = read_report("npm", TaskKind::Outdated, outdated, "").unwrap();
    assert_eq!(found[0].latest.as_deref(), Some("19.1.0"));
    assert_eq!(
        read_report("npm", TaskKind::Outdated, "", ""),
        Some(Vec::new())
    );

    let twice = r#"{"advisories":{"1":{"module_name":"lodash","severity":"low","title":"a"},
        "2":{"module_name":"lodash","severity":"high","title":"b"}}}"#;
    let found = read_report("pnpm", TaskKind::Audit, twice, "").unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].note.as_deref(), Some("b (and 1 more)"));

    let locked = r#"{"locked":[{"name":"a/b","version":"1.0","latest":"2.0"}]}"#;
    assert_eq!(
        read_report("composer", TaskKind::Outdated, locked, "")
            .unwrap()
            .len(),
        1
    );

    let none = r#"{"advisories":[],"abandoned":[]}"#;
    assert_eq!(
        read_report("composer", TaskKind::Audit, none, ""),
        Some(Vec::new())
    );

    let cargo = "    Updating crates.io index\n    Updating serde v1.0.1 -> v1.0.2\n";
    let found = read_report("cargo", TaskKind::Outdated, cargo, "").unwrap();
    assert_eq!((found.len(), found[0].name.as_str()), (1, "serde"));

    // An unreachable registry is a failure, not a clean result.
    let offline = r#"{"message":"request failed","error":{"summary":""}}"#;
    assert_eq!(read_report("npm", TaskKind::Audit, offline, ""), None);
    assert_eq!(read_report("composer", TaskKind::Audit, "", ""), None);
}

#[test]
fn a_failed_check_that_found_nothing_is_not_a_clean_one() {
    let npm = |code, found| believable("npm", TaskKind::Outdated, code, found);
    assert!(npm(Some(0), 0));
    assert!(npm(Some(1), 3));
    assert!(!npm(Some(1), 0));
    assert!(!npm(None, 0));
    assert!(believable("composer", TaskKind::Audit, Some(2), 0));
    assert!(!believable("composer", TaskKind::Audit, Some(100), 0));
    assert!(!believable("cargo", TaskKind::Outdated, Some(101), 2));
}

fn entry(id: u64, project: &str) -> Entry {
    Entry {
        task: Task {
            id,
            kind: TaskKind::Audit,
            project_id: Some(project.into()),
            title: String::new(),
            state: TaskState::Done,
            step: 0,
            steps: 1,
            command: String::new(),
            summary: String::new(),
            packages: Vec::new(),
            skipped: Vec::new(),
            lines: (0..20).map(|n| n.to_string()).collect(),
            root: String::new(),
            started_at: 0,
            finished_at: Some(0),
        },
        cancel: Arc::new(AtomicBool::new(false)),
    }
}

#[test]
fn trimming_old_tasks_keeps_the_last_result_of_every_project() {
    let mut entries: Vec<Entry> = (0..90).map(|n| entry(n, &format!("p{n}"))).collect();
    entries.push(entry(90, "p0"));
    trim(&mut entries);
    // Only the superseded audit of p0 could go.
    assert_eq!(entries.len(), 90);
    assert_eq!(entries[0].task.id, 1);
    assert_eq!(entries[0].task.lines.len(), KEPT_TAIL);
    assert_eq!(entries[89].task.lines.len(), 20);
}

#[test]
fn a_report_on_one_line_does_not_fill_the_output() {
    let manager = TaskManager::default();
    manager.lock().1.push(entry(1, "p"));
    let item = format!("{{\"note\":\"{}\"}},", "lorem ipsum ".repeat(50));
    let output = format!("reading\n[{}]\ndone\n", item.repeat(2000));
    let show = |keep: Option<Arc<Mutex<String>>>| -> Vec<String> {
        manager.change(1, |task| task.lines.clear());
        let stream = std::io::Cursor::new(output.clone());
        manager
            .follow(1, Some(stream), keep)
            .unwrap()
            .join()
            .unwrap();
        manager.list()[0].lines.iter().cloned().collect()
    };
    let report = Arc::new(Mutex::new(String::new()));
    assert_eq!(show(Some(Arc::clone(&report))), ["reading", "done"]);
    assert_eq!(*report.lock().unwrap(), output);
    let plain = show(None);
    assert_eq!(plain.len(), 3);
    assert!(plain[1].len() <= KEPT_LINE);
}

#[test]
fn names_for_new_projects_cannot_escape_the_folder() {
    let parent = fixture(&[("taken/x", "")]);
    for bad in ["", "../x", "a/b", "-x", "Has Space", "taken"] {
        assert!(new_project_target(&parent, bad).is_err(), "{bad}");
    }
    assert_eq!(
        new_project_target(&parent, "my-app").unwrap(),
        parent.join("my-app")
    );
    fs::remove_dir_all(parent).unwrap();
}

#[cfg_attr(windows, allow(dead_code))]
fn wait(manager: &TaskManager, id: u64) -> Task {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let task = manager.list().into_iter().find(|t| t.id == id).unwrap();
        if task.state != TaskState::Running {
            return task;
        }
        assert!(
            Instant::now() < deadline,
            "task did not finish: {:?}",
            task.lines
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_check_names_what_it_could_not_cover() {
    let root = fixture(&[
        ("package.json", "{}"),
        ("yarn.lock", ""),
        ("composer.json", "{}"),
    ]);
    let (steps, skipped) = plan(&root, TaskKind::Audit);
    assert!(steps.is_empty());
    assert_eq!(
        skipped,
        [
            "package.json (yarn is not supported)",
            "composer.json (no lockfile)"
        ]
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_report_is_found_below_a_warning_that_holds_braces() {
    let text = " WARN  Unsupported engine: {\"node\":\">=99\"}\n{\"left-pad\":{}}";
    assert!(document(text).unwrap().get("left-pad").is_some());
}

#[cfg(unix)]
#[test]
fn a_task_reports_output_and_can_be_stopped() {
    let root = fixture(&[("x", "")]);
    let manager = TaskManager::default();
    let run = |program: &str, args: &[&str]| {
        manager
            .spawn(
                TaskKind::Install,
                None,
                "t".into(),
                root.clone(),
                vec![step(&root, &root, program, args)],
                Vec::new(),
            )
            .unwrap()
    };
    let done = wait(&manager, run("echo", &["API_TOKEN=abc123secret"]).id);
    assert_eq!(done.state, TaskState::Done);
    assert!(done.lines.iter().any(|l| l.contains("API_TOKEN")));
    assert!(!done
        .lines
        .iter()
        .any(|l| l.contains("abc123secret") && !l.starts_with('$')));

    assert_eq!(
        wait(&manager, run("false", &[]).id).state,
        TaskState::Failed
    );

    let slow = run("sleep", &["30"]);
    assert!(manager.busy(&root));
    assert!(manager
        .spawn(
            TaskKind::Install,
            None,
            "t".into(),
            root.clone(),
            vec![step(&root, &root, "true", &[])],
            Vec::new()
        )
        .is_err());
    assert!(manager.hold(&root).is_err(), "not while a task works there");
    manager.cancel(slow.id);
    assert_eq!(wait(&manager, slow.id).state, TaskState::Stopped);
    assert!(!manager.busy(&root));

    // Something that left the process group keeps the output open.
    let stray = run("sh", &["-c", "setsid sleep 20 & echo started"]);
    let began = Instant::now();
    assert_eq!(wait(&manager, stray.id).state, TaskState::Done);
    assert!(began.elapsed() < Duration::from_secs(10));

    let held = manager.hold(&root).unwrap();
    let refused = manager.spawn(
        TaskKind::Install,
        None,
        "t".into(),
        root.clone(),
        vec![step(&root, &root, "true", &[])],
        Vec::new(),
    );
    assert!(refused.unwrap_err().to_string().contains("cleanup"));
    drop(held);
    assert_eq!(wait(&manager, run("true", &[]).id).state, TaskState::Done);
    fs::remove_dir_all(root).unwrap();
}
