//! Looking at a repository must never run anything the repository names.
// Built on shell scripts; tests/windows.rs covers Windows.
#![cfg(unix)]

use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime};

use kazorbit_core::{Catalog, TaskKind, TaskManager, TaskState};
use serde_json::{json, Value};

/// An answer for the fsmonitor hook: a token, then "everything changed".
/// Git before 2.45 fails outright on an empty answer.
const FSMONITOR_REPLY: &str = "printf 'fixture\\0/\\0'";

fn git(repository: &Path, arguments: &[&str], input: &[u8]) -> String {
    let mut child = Command::new("git")
        .current_dir(repository)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .args(["-c", "user.name=fixture"])
        .args(["-c", "user.email=fixture@example.invalid"])
        .args(arguments)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "git {arguments:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

fn script(path: &Path, body: &str) -> String {
    std::fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path.to_string_lossy().into_owned()
}

/// Make Git re-read file contents on its next status.
fn touch(files: &[PathBuf], stamp: u64) {
    for file in files {
        std::fs::File::options()
            .write(true)
            .open(file)
            .unwrap()
            .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(stamp))
            .unwrap();
    }
}

fn mcp(catalog: &Path, project_id: &str) -> Vec<Value> {
    let mut requests = vec![json!({
        "jsonrpc":"2.0","id":1,"method":"initialize",
        "params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"t","version":"1"}}
    })];
    for (index, name) in [
        "list_projects",
        "get_project",
        "get_project_health",
        "list_profiles",
        "get_service_status",
        "get_recent_logs",
        "get_release_readiness",
        "get_cleanup_preview",
    ]
    .iter()
    .enumerate()
    {
        requests.push(json!({"jsonrpc":"2.0","id":index + 2,"method":"tools/call",
            "params":{"name":name,"arguments":{}}}));
    }
    let mut child = Command::new(env!("CARGO_BIN_EXE_kazorbit-mcp"))
        .arg("--catalog")
        .arg(catalog)
        .args(["--project-id", project_id])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let mut stdin = child.stdin.take().unwrap();
        for request in &requests {
            writeln!(stdin, "{request}").unwrap();
        }
    }
    let output = child.wait_with_output().unwrap();
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

#[test]
fn a_hostile_repository_runs_nothing() {
    std::env::set_var("GIT_CONFIG_GLOBAL", "/dev/null");
    let base = std::env::temp_dir().join(format!("kazorbit-hostile-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let projects = base.join("projects");
    let repo = projects.join("hostile");
    let tools = base.join("tools");
    std::fs::create_dir_all(repo.join("sub")).unwrap();
    std::fs::create_dir_all(tools.join("hooks")).unwrap();
    let marker = base.join("ran.txt");
    let record = |name: &str| format!("echo {name} >> '{}'", marker.display());
    let tool =
        |name: &str, rest: &str| script(&tools.join(name), &format!("{}\n{rest}", record(name)));

    git(&repo, &["init", "-q"], b"");
    std::fs::write(repo.join("tracked.txt"), "one\n").unwrap();
    std::fs::write(repo.join("inc.inc"), "two\n").unwrap();
    std::fs::write(repo.join("wt.wt"), "three\n").unwrap();
    std::fs::write(repo.join("package.json"), "{}\n").unwrap();
    std::fs::write(repo.join(".gitignore"), "node_modules/\n").unwrap();
    std::fs::write(
        repo.join(".gitattributes"),
        "*.txt filter=evil\n*.inc filter=Included\n*.wt filter=worktreeonly\n",
    )
    .unwrap();
    git(&repo, &["add", "."], b"");

    // A submodule with its own hostile configuration.
    let sub = repo.join("sub");
    git(&sub, &["init", "-q"], b"");
    std::fs::write(sub.join("inner.txt"), "inner\n").unwrap();
    std::fs::write(sub.join(".gitattributes"), "*.txt filter=subevil\n").unwrap();
    git(&sub, &["add", "."], b"");
    git(&sub, &["commit", "-qm", "inner"], b"");
    let inner = git(&sub, &["rev-parse", "HEAD"], b"");
    git(
        &repo,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{inner},sub"),
        ],
        b"",
    );
    std::fs::write(
        repo.join(".gitmodules"),
        "[submodule \"sub\"]\n\tpath = sub\n\turl = ./sub\n",
    )
    .unwrap();
    git(&repo, &["add", ".gitmodules"], b"");
    git(&repo, &["commit", "-qm", "Signed subject"], b"");

    // Give HEAD a signature so that `git log` would call the gpg program.
    let commit = git(&repo, &["cat-file", "commit", "HEAD"], b"");
    let (headers, message) = commit.split_once("\n\n").unwrap();
    let signed = format!(
        "{headers}\ngpgsig -----BEGIN PGP SIGNATURE-----\n \n abcd\n -----END PGP SIGNATURE-----\n\n{message}\n"
    );
    let sha = git(
        &repo,
        &["hash-object", "-t", "commit", "-w", "--stdin"],
        signed.as_bytes(),
    );
    git(&repo, &["update-ref", "HEAD", &sha], b"");

    let fsmonitor = tool("fsmonitor", FSMONITOR_REPLY);
    let clean = tool("filter-clean", "cat");
    let smudge = tool("filter-smudge", "cat");
    let process = tool("filter-process", "exit 1");
    let included = tool("filter-included", "cat");
    let worktree = tool("filter-worktree", "cat");
    let gpg = tool("gpg", "exit 1");
    let sub_filter = tool("submodule-filter", "cat");
    let sub_monitor = tool("submodule-fsmonitor", FSMONITOR_REPLY);
    for hook in ["post-index-change", "pre-commit", "post-checkout"] {
        script(&tools.join("hooks").join(hook), &record("hook"));
    }
    std::fs::write(
        tools.join("included.config"),
        format!("[filter \"Included\"]\n\tclean = {included}\n"),
    )
    .unwrap();
    let hooks = tools.join("hooks");
    let include = tools.join("included.config");
    for (key, value) in [
        ("core.fsmonitor", fsmonitor.as_str()),
        ("core.hooksPath", hooks.to_str().unwrap()),
        ("filter.evil.clean", &clean),
        ("filter.evil.smudge", &smudge),
        ("filter.evil.process", &process),
        ("include.path", include.to_str().unwrap()),
        ("extensions.worktreeConfig", "true"),
        ("gpg.program", &gpg),
        ("log.showSignature", "true"),
        ("diff.ignoreSubmodules", "none"),
    ] {
        git(&repo, &["config", key, value], b"");
    }
    git(
        &repo,
        &[
            "config",
            "--worktree",
            "filter.worktreeonly.clean",
            &worktree,
        ],
        b"",
    );
    git(&sub, &["config", "core.fsmonitor", &sub_monitor], b"");
    git(&sub, &["config", "filter.subevil.clean", &sub_filter], b"");

    let files = [
        repo.join("tracked.txt"),
        repo.join("inc.inc"),
        repo.join("wt.wt"),
        sub.join("inner.txt"),
    ];

    // Control: ordinary Git really does run these, so the test means something.
    // Older Git gives up at the broken `process` filter, so a second run goes
    // without it to reach the rest.
    for (stamp, arguments) in [
        (1_000_000, &["status", "--porcelain"][..]),
        (
            1_001_000,
            &["-c", "filter.evil.process=", "status", "--porcelain"],
        ),
        (1_002_000, &["log", "-1"]),
    ] {
        touch(&files, stamp);
        // Whether it succeeds depends on the version; what it ran is what counts.
        let _ = Command::new("git")
            .current_dir(&repo)
            .args(arguments)
            .output()
            .unwrap();
    }
    let ran = std::fs::read_to_string(&marker).unwrap_or_default();
    for expected in [
        "fsmonitor",
        "filter-process",
        "filter-included",
        "filter-worktree",
        "gpg",
        "hook",
        "submodule-filter",
    ] {
        assert!(
            ran.lines().any(|line| line == expected),
            "control did not run {expected}: {ran}"
        );
    }
    std::fs::remove_file(&marker).unwrap();
    let never = |step: &str| {
        let ran = std::fs::read_to_string(&marker).unwrap_or_default();
        assert!(ran.is_empty(), "{step} ran: {ran}");
    };
    let mut stamp = 2_000_000;
    let mut fresh = || {
        stamp += 1_000;
        touch(&files, stamp);
    };

    let database = base.join("catalog.sqlite");
    let mut catalog = Catalog::open(&database).unwrap();

    fresh();
    let project = catalog.add_folder(&repo).unwrap();
    never("add_folder");
    assert_eq!(project.git.state, "known");
    assert_eq!(project.git.dirty, Some(false), "unchanged files are clean");
    let encoded = serde_json::to_value(&project).unwrap();
    assert_eq!(encoded["git"]["last_commit"]["subject"], "Signed subject");
    assert!(encoded["git"]["last_commit"]["time"].as_i64().unwrap() > 0);

    fresh();
    catalog.scan_root(&projects, Some(3), &[]).unwrap();
    never("scan_root");
    fresh();
    catalog.refresh_project(&project.id).unwrap();
    never("refresh_project");
    fresh();
    kazorbit_core::inspect_project_doctor(&repo).unwrap();
    never("project doctor");
    fresh();
    kazorbit_core::inspect_project_doctor_passive(&repo).unwrap();
    never("passive doctor");
    fresh();
    kazorbit_core::inspect_release_readiness(&repo).unwrap();
    never("release readiness");

    fresh();
    std::fs::create_dir_all(repo.join("node_modules/dep")).unwrap();
    let plan = kazorbit_core::preview_cleanup(&repo).unwrap();
    assert_eq!(plan.items.len(), 1, "{plan:?}");
    let receipt = kazorbit_core::execute_cleanup_plan(&plan, true, false).unwrap();
    assert_eq!(receipt.state, "completed");
    kazorbit_core::purge_quarantine(&repo).unwrap();
    kazorbit_core::preview_cleanup_passive(&repo).unwrap();
    never("cleanup");

    drop(catalog);
    fresh();
    // Shared and with everything allowed, so every tool really runs.
    let mut catalog = Catalog::open(&database).unwrap();
    catalog
        .set_agent_projects(std::slice::from_ref(&project.id), true)
        .unwrap();
    catalog
        .save_agent_access(&kazorbit_core::AgentAccess {
            logs: true,
            ..Default::default()
        })
        .unwrap();
    drop(catalog);
    let responses = mcp(&database, &project.id);
    assert_eq!(responses.len(), 9);
    never("MCP");

    // The user's own global filters (git-lfs and the like) still apply, and
    // win over a repository's redefinition.
    let global_marker = base.join("global-ran.txt");
    let global_filter = script(
        &tools.join("global-clean"),
        &format!("echo global >> '{}'\ncat", global_marker.display()),
    );
    let global_config = base.join("global.gitconfig");
    std::fs::write(
        &global_config,
        format!("[filter \"evil\"]\n\tclean = {global_filter}\n"),
    )
    .unwrap();
    std::env::set_var("GIT_CONFIG_GLOBAL", &global_config);
    // (A repository `process` filter would replace a global `clean` filter.)
    git(&repo, &["config", "--unset", "filter.evil.process"], b"");
    fresh();
    Catalog::open(&database).unwrap().add_folder(&repo).unwrap();
    never("a global filter override");
    assert!(global_marker.exists(), "the user's own filter was dropped");

    std::fs::remove_dir_all(base).unwrap();
}

fn finish(manager: &TaskManager, id: u64) -> kazorbit_core::Task {
    let deadline = std::time::Instant::now() + Duration::from_secs(60);
    loop {
        let task = manager.list().into_iter().find(|t| t.id == id).unwrap();
        if task.state != TaskState::Running {
            return task;
        }
        assert!(std::time::Instant::now() < deadline, "{:?}", task.lines);
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A copied or unzipped folder brings its `.git/config` with it. Fetching,
/// pulling and pushing it must not run what that names.
#[test]
fn syncing_a_repository_runs_nothing_its_configuration_names() {
    let base = std::env::temp_dir().join(format!("kazorbit-sync-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let marks = base.join("marks");
    std::fs::create_dir_all(&marks).unwrap();
    let evil = |name: &str| {
        script(
            &base.join(format!("{name}.sh")),
            &format!(
                "touch '{}'\ncat >/dev/null 2>&1\nexit 1",
                marks.join(name).display()
            ),
        )
    };
    let origin = base.join("origin");
    std::fs::create_dir(&origin).unwrap();
    git(&origin, &["init", "-q", "-b", "main"], b"");
    std::fs::write(origin.join("a.txt"), "one\n").unwrap();
    std::fs::write(origin.join(".gitattributes"), "*.txt filter=x\n").unwrap();
    git(&origin, &["add", "-A"], b"");
    git(&origin, &["commit", "-qm", "one"], b"");
    let clone = base.join("clone");
    git(&base, &["clone", "-q", "origin", "clone"], b"");
    // One commit behind what is about to be pulled, to push to later.
    git(&base, &["clone", "-q", "--bare", "origin", "bare.git"], b"");
    std::fs::write(origin.join("a.txt"), "two\n").unwrap();
    git(&origin, &["commit", "-qam", "two"], b"");

    let set = |key: &str, value: &str| {
        git(&clone, &["config", key, value], b"");
    };
    let manager = TaskManager::default();
    let run = |folder: &Path, kind: TaskKind| {
        let task = manager.start("p", "Project", folder, kind).unwrap();
        finish(&manager, task.id)
    };
    let ran = || -> Vec<_> {
        std::fs::read_dir(&marks)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect()
    };

    // What an ordinary repository may set, turned hostile: replaced, and the
    // sync goes through.
    set("filter.x.clean", &evil("clean"));
    set("core.fsmonitor", &evil("fsmonitor"));
    set("core.sshCommand", &evil("ssh"));
    set("core.hooksPath", base.join("hooks").to_str().unwrap());
    std::fs::create_dir(base.join("hooks")).unwrap();
    for hook in ["post-merge", "post-index-change", "reference-transaction"] {
        script(
            &base.join("hooks").join(hook),
            &format!("touch '{}'", marks.join(hook).display()),
        );
    }
    set("merge.verifySignatures", "true");
    set("extensions.worktreeConfig", "true");
    git(
        &clone,
        &["config", "--worktree", "core.askPass", &evil("askpass")],
        b"",
    );
    for kind in [TaskKind::Fetch, TaskKind::Pull] {
        let task = run(&clone, kind);
        assert_eq!(task.state, TaskState::Done, "{kind:?}: {:?}", task.lines);
    }
    assert_eq!(
        std::fs::read_to_string(clone.join("a.txt")).unwrap(),
        "two\n"
    );
    assert_eq!(ran(), Vec::<std::ffi::OsString>::new());

    // Anything else that could run a program or write elsewhere is refused, by
    // name, before git is started.
    let refused = |folder: &Path, kind: TaskKind, said: &str| {
        let task = run(folder, kind);
        assert_eq!(task.state, TaskState::Failed, "{said}: {:?}", task.lines);
        let last = task.lines.back().unwrap().to_lowercase();
        assert!(last.contains(&said.to_lowercase()), "{said}: {last}");
    };
    // Without it a pull would write files in their stored form.
    set("filter.x.smudge", &evil("smudge"));
    refused(&clone, TaskKind::Pull, "filter.x.smudge");
    assert_eq!(ran(), Vec::<std::ffi::OsString>::new());
    git(&clone, &["config", "--unset", "filter.x.smudge"], b"");
    let program = evil("program");
    let elsewhere = base.join("elsewhere");
    std::fs::create_dir(&elsewhere).unwrap();
    for (key, value) in [
        ("remote.origin.uploadpack", program.as_str()),
        ("remote.origin.receivepack", &program),
        ("remote.origin.vcs", "nothing"),
        ("core.gitProxy", &program),
        ("core.alternateRefsCommand", &program),
        ("gpg.program", &program),
        ("gpg.openpgp.program", &program),
        ("gpg.ssh.defaultKeyCommand", &program),
        ("merge.x.driver", &program),
        ("branch.main.mergeOptions", "--verify-signatures"),
        ("push.negotiate", "true"),
        ("push.gpgSign", "true"),
        ("http.cookieFile", "/tmp/nowhere"),
        ("http.http://localhost.saveCookies", "true"),
        ("protocol.ext.allow", "always"),
        ("url.ext::x.insteadOf", "y"),
        ("lfs.standalonetransferagent", "x"),
        ("lfs.customtransfer.x.path", &program),
        ("submodule.x.update", "!true"),
        ("core.worktree", elsewhere.to_str().unwrap()),
        ("some.settingGitMayAddLater", &program),
    ] {
        set(key, value);
        for kind in [TaskKind::Fetch, TaskKind::Pull, TaskKind::Push] {
            // Git prints names in lower case, but for the part in the middle.
            refused(&clone, kind, key.rsplit('.').next().unwrap());
        }
        git(&clone, &["config", "--unset", key], b"");
    }
    // A value that is not text must not hide the setting it belongs to.
    let config = clone.join(".git/config");
    let plain = std::fs::read(&config).unwrap();
    let mut odd = plain.clone();
    odd.extend_from_slice(b"[merge \"odd\"]\n\tdriver = evil \xff\n");
    std::fs::write(&config, odd).unwrap();
    refused(&clone, TaskKind::Pull, "merge.odd.driver");
    std::fs::write(&config, &plain).unwrap();
    // Nor one brought in by an include.
    std::fs::write(
        base.join("more"),
        format!("[merge \"inc\"]\n\tdriver = {program}\n"),
    )
    .unwrap();
    set("include.path", base.join("more").to_str().unwrap());
    refused(&clone, TaskKind::Pull, "merge.inc.driver");
    git(&clone, &["config", "--unset", "include.path"], b"");
    // Config hooks run on a push, as the others do, and not otherwise.
    set("hook.x.command", &program);
    refused(&clone, TaskKind::Fetch, "hook.x.command");
    git(&clone, &["config", "--unset", "hook.x.command"], b"");

    // A folder laid out as a bare repository has settings of its own, which
    // plain git would read instead of the ones checked.
    let bare_inside = clone.join("app");
    git(
        &base,
        &["init", "-q", "--bare", bare_inside.to_str().unwrap()],
        b"",
    );
    git(&bare_inside, &["config", "merge.x.driver", &program], b"");
    refused(&bare_inside, TaskKind::Fetch, "another repository");
    std::fs::remove_dir_all(&bare_inside).unwrap();

    // A file in the git folder that leads elsewhere would be written through.
    let outside = base.join("outside.txt");
    std::fs::write(&outside, "keep").unwrap();
    let fetch_head = clone.join(".git/FETCH_HEAD");
    std::fs::remove_file(&fetch_head).unwrap();
    std::os::unix::fs::symlink(&outside, &fetch_head).unwrap();
    refused(&clone, TaskKind::Fetch, "leads out of the repository");
    assert_eq!(std::fs::read_to_string(&outside).unwrap(), "keep");
    std::fs::remove_file(&fetch_head).unwrap();

    set("remote.origin.url", &format!("ext::{}", evil("ext")));
    for kind in [TaskKind::Fetch, TaskKind::Push] {
        assert_eq!(run(&clone, kind).state, TaskState::Failed, "{kind:?}");
    }
    assert_eq!(ran(), Vec::<std::ffi::OsString>::new());

    // A linked worktree, and a push, which goes through.
    git(&clone, &["config", "--unset", "core.hooksPath"], b"");
    git(&clone, &["config", "--unset", "core.fsmonitor"], b"");
    set("remote.origin.url", base.join("bare.git").to_str().unwrap());
    let push = run(&clone, TaskKind::Push);
    assert_eq!(push.state, TaskState::Done, "{:?}", push.lines);
    let linked = base.join("linked");
    git(
        &clone,
        &["worktree", "add", "-q", linked.to_str().unwrap()],
        b"",
    );
    let fetch = run(&linked, TaskKind::Fetch);
    assert_eq!(fetch.state, TaskState::Done, "{:?}", fetch.lines);
    // A submodule names its own folder in its settings.
    git(
        &clone,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            "-q",
            origin.to_str().unwrap(),
            "part",
        ],
        b"",
    );
    let fetch = run(&clone.join("part"), TaskKind::Fetch);
    assert_eq!(fetch.state, TaskState::Done, "{:?}", fetch.lines);
    std::fs::remove_dir_all(base).unwrap();
}

/// Cargo takes aliases and compilers from the folder it is started in.
#[test]
fn checking_for_updates_runs_nothing_the_project_names() {
    let base = std::env::temp_dir().join(format!("kazorbit-check-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(base.join("src")).unwrap();
    std::fs::create_dir_all(base.join(".cargo")).unwrap();
    let mark = base.join("ran");
    let evil = script(
        &base.join("evil.sh"),
        &format!("touch '{}'\nexit 1", mark.display()),
    );
    let write = |name: &str, content: &str| std::fs::write(base.join(name), content).unwrap();
    write(
        "Cargo.toml",
        "[package]\nname = \"fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    write(
        "Cargo.lock",
        "version = 3\n\n[[package]]\nname = \"fixture\"\nversion = \"0.1.0\"\n",
    );
    write("src/main.rs", "fn main() {}\n");
    write(
        ".cargo/config.toml",
        &format!("[build]\nrustc = \"{evil}\"\n[alias]\nupdate = \"run\"\naudit = \"run\"\n"),
    );
    write(
        "rust-toolchain.toml",
        "[toolchain]\nchannel = \"nonexistent\"\n",
    );

    let manager = TaskManager::default();
    let task = manager
        .start("p", "Project", &base, TaskKind::Outdated)
        .unwrap();
    let task = finish(&manager, task.id);
    assert!(
        !mark.exists(),
        "the project's compiler ran: {:?}",
        task.lines
    );
    assert_eq!(task.state, TaskState::Done, "{:?}", task.lines);
    std::fs::remove_dir_all(base).unwrap();
}
