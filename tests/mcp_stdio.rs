// Built on shell scripts; tests/windows.rs covers Windows.
#![cfg(unix)]
use std::io::Write;
use std::net::{Ipv4Addr, TcpListener};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use kazorbit_core::{agent_calls, AgentAccess, Catalog};
use serde_json::{json, Value};

fn fixture(name: &str) -> (PathBuf, String, String) {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!(
        "kazorbit-mcp-{name}-{}-{nonce}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let first = root.join("selected project");
    let second = root.join("other project");
    std::fs::create_dir_all(&first).unwrap();
    std::fs::create_dir_all(&second).unwrap();
    std::fs::write(first.join("package.json"), r#"{"scripts":{"dev":"vite"}}"#).unwrap();
    std::fs::write(second.join("package.json"), r#"{"scripts":{"dev":"vite"}}"#).unwrap();
    let mut catalog = Catalog::open(&root.join("catalog.sqlite")).unwrap();
    let selected = catalog.add_folder(&first).unwrap();
    let other = catalog.add_folder(&second).unwrap();
    catalog
        .save_service_profile(
            &selected.id,
            None,
            "Selected profile",
            &[node("server.js", &first, "PORT")],
        )
        .unwrap();
    catalog
        .save_service_profile(
            &other.id,
            None,
            "Other secret profile",
            &[node("other.js", &second, "OTHER_SECRET")],
        )
        .unwrap();
    catalog
        .set_agent_projects(std::slice::from_ref(&selected.id), true)
        .unwrap();
    drop(catalog);
    (root.join("catalog.sqlite"), selected.id, other.id)
}

fn node(script: &str, cwd: &Path, env_ref: &str) -> kazorbit_core::ServiceSpec {
    kazorbit_core::ServiceSpec {
        id: "main".into(),
        executable: "node".into(),
        args: vec![script.into()],
        cwd: cwd.to_string_lossy().into_owned(),
        env_refs: vec![env_ref.into()],
        ..Default::default()
    }
}

fn allow_logs(catalog: &Path) {
    Catalog::open(catalog)
        .unwrap()
        .save_agent_access(&AgentAccess {
            logs: true,
            ..Default::default()
        })
        .unwrap();
}

fn run_server(catalog: &Path, project_id: &str, requests: &[Value]) -> Vec<Value> {
    run_server_with_path(catalog, project_id, requests, None)
}

fn run_server_with_path(
    catalog: &Path,
    project_id: &str,
    requests: &[Value],
    path_prefix: Option<&Path>,
) -> Vec<Value> {
    let mut command = Command::new(env!("CARGO_BIN_EXE_kazorbit-mcp"));
    command
        .arg("--catalog")
        .arg(catalog)
        .arg("--project-id")
        .arg(project_id)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(path_prefix) = path_prefix {
        let inherited = std::env::var_os("PATH").unwrap_or_default();
        let path = std::env::join_paths(
            std::iter::once(path_prefix.to_path_buf())
                .chain(std::env::split_paths(&inherited))
                .map(|path| path.as_os_str().to_owned()),
        )
        .unwrap();
        command.env("PATH", path);
    }
    let mut child = command.spawn().unwrap();
    {
        let stdin = child.stdin.as_mut().unwrap();
        for request in requests {
            writeln!(stdin, "{}", serde_json::to_string(request).unwrap()).unwrap();
        }
    }
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "server failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn initialize(id: i64) -> Value {
    json!({
        "jsonrpc":"2.0",
        "id":id,
        "method":"initialize",
        "params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"test","version":"1"}}
    })
}

fn call(id: i64, name: &str, arguments: Value) -> Value {
    json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":name,"arguments":arguments}})
}

#[test]
fn stdio_lifecycle_lists_exactly_the_read_only_tools() {
    let (catalog, selected, _) = fixture("lifecycle");
    let responses = run_server(
        &catalog,
        &selected,
        &[
            initialize(1),
            json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
            json!({"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}),
            json!({"jsonrpc":"2.0","id":3,"method":"shutdown"}),
        ],
    );
    assert_eq!(responses.len(), 3);
    assert_eq!(responses[0]["result"]["protocolVersion"], "2024-11-05");
    let names: Vec<&str> = responses[1]["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        vec![
            "list_projects",
            "get_project",
            "get_project_health",
            "list_profiles",
            "get_service_status",
            "get_recent_logs",
            "get_release_readiness",
            "get_cleanup_preview",
        ]
    );
    assert!(responses[2]["result"].is_object());
    let _ = std::fs::remove_dir_all(catalog.parent().unwrap());
}

#[test]
fn every_allowed_tool_returns_versioned_structured_content_in_selected_scope() {
    let (catalog, selected, other) = fixture("tools");
    allow_logs(&catalog);
    let responses = run_server(
        &catalog,
        &selected,
        &[
            initialize(1),
            call(2, "list_projects", json!({})),
            call(3, "get_project", json!({})),
            call(4, "get_project_health", json!({})),
            call(5, "list_profiles", json!({})),
            call(6, "get_service_status", json!({})),
            call(7, "get_recent_logs", json!({"limit": 500})),
            call(8, "get_release_readiness", json!({})),
            call(9, "get_cleanup_preview", json!({})),
            json!({"jsonrpc":"2.0","id":10,"method":"shutdown"}),
        ],
    );
    for response in &responses[1..9] {
        assert_eq!(response["result"]["isError"], false, "{response}");
        let structured = &response["result"]["structuredContent"];
        assert_eq!(structured["schema_version"], "kazorbit.mcp.v1");
        assert!(structured["data"].is_object() || structured["data"].is_array());
        assert!(!serde_json::to_string(response).unwrap().contains(&other));
    }
    let list = &responses[1]["result"]["structuredContent"]["data"];
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert_eq!(list[0]["id"], selected);
    let profiles = &responses[4]["result"]["structuredContent"]["data"];
    assert_eq!(profiles.as_array().unwrap().len(), 1);
    assert_eq!(profiles[0]["name"], "Selected profile");
    assert_eq!(profiles[0]["env_refs"], json!(["PORT"]));
    let _ = std::fs::remove_dir_all(catalog.parent().unwrap());
}

#[test]
fn unknown_and_mutating_tools_are_denied_without_catalog_changes() {
    let (catalog, selected, _) = fixture("deny");
    let before = std::fs::read(&catalog).unwrap();
    let responses = run_server(
        &catalog,
        &selected,
        &[
            initialize(1),
            call(2, "read_file", json!({"path":"/etc/passwd"})),
            call(3, "execute_cleanup", json!({"confirmed":true})),
            call(4, "update_metadata", json!({"name":"renamed"})),
            json!({"jsonrpc":"2.0","id":5,"method":"shutdown"}),
        ],
    );
    for response in &responses[1..4] {
        assert!(response["error"].is_object() || response["result"]["isError"] == true);
    }
    assert_eq!(before, std::fs::read(&catalog).unwrap());
    let _ = std::fs::remove_dir_all(catalog.parent().unwrap());
}

#[test]
fn malformed_arguments_and_cross_project_ids_fail_closed() {
    let (catalog, selected, other) = fixture("validation");
    let responses = run_server(
        &catalog,
        &selected,
        &[
            initialize(1),
            call(2, "list_projects", json!({"unexpected":true})),
            call(3, "get_project", json!({"id":other})),
            call(4, "get_recent_logs", json!({"limit":-1})),
            call(5, "get_cleanup_preview", json!({"path":"/tmp"})),
            json!({"jsonrpc":"2.0","id":6,"method":"shutdown"}),
        ],
    );
    assert!(responses[1]["error"].is_object() || responses[1]["result"]["isError"] == true);
    assert!(responses[2]["error"].is_object() || responses[2]["result"]["isError"] == true);
    assert!(responses[3]["error"].is_object() || responses[3]["result"]["isError"] == true);
    assert!(responses[4]["error"].is_object() || responses[4]["result"]["isError"] == true);
    let _ = std::fs::remove_dir_all(catalog.parent().unwrap());
}

#[test]
fn recent_logs_are_bounded_and_do_not_return_environment_values() {
    let (catalog, selected, _) = fixture("logs");
    allow_logs(&catalog);
    std::env::set_var("KAZORBIT_MCP_TEST_SECRET", "must-never-appear");
    let responses = run_server(
        &catalog,
        &selected,
        &[
            initialize(1),
            call(2, "get_recent_logs", json!({"limit": 50})),
            json!({"jsonrpc":"2.0","id":3,"method":"shutdown"}),
        ],
    );
    let text = serde_json::to_string(&responses[1]).unwrap();
    assert!(!text.contains("must-never-appear"));
    let logs = &responses[1]["result"]["structuredContent"]["data"];
    assert!(logs.as_array().unwrap().len() <= 50);
    std::env::remove_var("KAZORBIT_MCP_TEST_SECRET");
    let _ = std::fs::remove_dir_all(catalog.parent().unwrap());
}

/// Sends raw bytes and closes stdin, without any shutdown request.
fn run_raw(catalog: &Path, project_id: &str, input: &[u8]) -> Vec<Value> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_kazorbit-mcp"))
        .arg("--catalog")
        .arg(catalog)
        .arg("--project-id")
        .arg(project_id)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "server failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

#[test]
fn bad_input_gets_protocol_errors_and_end_of_input_exits() {
    let (catalog, selected, _) = fixture("protocol");
    let mut input = b"not json\n\xff\xfe\n[]\n{\"jsonrpc\":\"2.0\",\"id\":1}\n".to_vec();
    // A client reply must not be answered.
    input.extend_from_slice(b"{\"jsonrpc\":\"2.0\",\"id\":9,\"result\":{}}\n");
    writeln!(input, "{}", initialize(2)).unwrap();
    writeln!(input, "{}", call(3, "read_file", json!({}))).unwrap();
    let responses = run_raw(&catalog, &selected, &input);
    let codes: Vec<_> = responses
        .iter()
        .map(|response| response["error"]["code"].as_i64())
        .collect();
    assert_eq!(
        codes,
        vec![
            Some(-32700),
            Some(-32700),
            Some(-32600),
            Some(-32600),
            None,
            Some(-32602)
        ]
    );
    let _ = std::fs::remove_dir_all(catalog.parent().unwrap());
}

#[test]
fn tool_failures_are_results_marked_as_errors() {
    let (catalog, selected, _) = fixture("tool-errors");
    std::fs::remove_dir_all(catalog.parent().unwrap().join("selected project")).unwrap();
    let responses = run_server(
        &catalog,
        &selected,
        &[
            initialize(1),
            call(2, "get_project_health", json!({})),
            call(3, "get_recent_logs", json!({"limit":0})),
        ],
    );
    for response in &responses[1..] {
        assert_eq!(response["result"]["isError"], true, "{response}");
        let text = response["result"]["content"][0]["text"].as_str().unwrap();
        assert!(!text.is_empty());
    }
    let _ = std::fs::remove_dir_all(catalog.parent().unwrap());
}

#[test]
fn tools_have_their_own_descriptions() {
    let (catalog, selected, _) = fixture("descriptions");
    let responses = run_server(
        &catalog,
        &selected,
        &[
            initialize(1),
            json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
        ],
    );
    let descriptions: std::collections::BTreeSet<&str> = responses[1]["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["description"].as_str().unwrap())
        .collect();
    assert_eq!(descriptions.len(), 8);
    assert!(descriptions.iter().all(|text| text.len() > 60));
    let _ = std::fs::remove_dir_all(catalog.parent().unwrap());
}

#[test]
fn list_projects_option_prints_only_shared_ids_without_changing_the_catalog() {
    let (catalog, selected, other) = fixture("list-option");
    let before = std::fs::read(&catalog).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_kazorbit-mcp"))
        .arg("--catalog")
        .arg(&catalog)
        .arg("--list-projects")
        .output()
        .unwrap();
    assert!(output.status.success());
    let text = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<Vec<&str>> = text
        .lines()
        .map(|line| line.split('\t').collect())
        .collect();
    assert_eq!(lines.len(), 1, "{text}");
    assert_eq!(lines[0][0], selected);
    assert!(lines[0][2].ends_with("selected project"), "{text}");
    assert!(!text.contains(&other));
    assert_eq!(before, std::fs::read(&catalog).unwrap());
    let _ = std::fs::remove_dir_all(catalog.parent().unwrap());
}

#[cfg(unix)]
#[test]
fn health_and_all_tools_are_passive_against_fake_path_tools_and_declared_port() {
    let (catalog, selected, _) = fixture("passive-probes");
    allow_logs(&catalog);
    let root = catalog.parent().unwrap();
    let selected_root = root.join("selected project");
    let marker = root.join("outside-marker");
    let fake_bin = root.join("fake-bin");
    std::fs::create_dir_all(&fake_bin).unwrap();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    std::fs::write(
        selected_root.join("package.json"),
        format!(r#"{{"packageManager":"npm@10","scripts":{{"dev":"vite --port {port}"}}}}"#),
    )
    .unwrap();
    std::fs::write(selected_root.join("compose.yml"), "services: {}\n").unwrap();
    std::fs::create_dir(selected_root.join(".git")).unwrap();
    for executable in ["docker", "git"] {
        let script = format!("#!/bin/sh\nprintf {executable} > '{}'\n", marker.display());
        let path = fake_bin.join(executable);
        std::fs::write(&path, script).unwrap();
        let mut permissions = std::fs::metadata(&path).unwrap().permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(path, permissions).unwrap();
    }
    let catalog_before = std::fs::read(&catalog).unwrap();
    let package_before = std::fs::read(selected_root.join("package.json")).unwrap();
    let compose_before = std::fs::read(selected_root.join("compose.yml")).unwrap();

    let responses = run_server_with_path(
        &catalog,
        &selected,
        &[
            initialize(1),
            call(2, "list_projects", json!({})),
            call(3, "get_project", json!({})),
            call(4, "get_project_health", json!({})),
            call(5, "list_profiles", json!({})),
            call(6, "get_service_status", json!({})),
            call(7, "get_recent_logs", json!({"limit": 20})),
            call(8, "get_release_readiness", json!({})),
            call(9, "get_cleanup_preview", json!({})),
            json!({"jsonrpc":"2.0","id":10,"method":"shutdown"}),
        ],
        Some(&fake_bin),
    );

    for response in &responses[1..9] {
        assert_eq!(response["result"]["isError"], false, "{response}");
        assert!(!serde_json::to_string(response)
            .unwrap()
            .contains("outside-marker"));
    }
    let health = &responses[3]["result"]["structuredContent"]["data"];
    let checks = health["checks"].as_array().unwrap();
    let state = |id: &str| {
        checks.iter().find(|check| check["id"] == id).unwrap()["state"]
            .as_str()
            .unwrap()
    };
    assert_eq!(state("tools"), "unknown");
    assert_eq!(state("ports"), "unknown");
    assert_eq!(state("docker"), "unknown");
    assert_eq!(state("git"), "unknown");
    assert!(checks.iter().any(|check| {
        check["id"] == "ports"
            && check["evidence"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item.as_str().unwrap().ends_with(": not checked"))
    }));
    assert_eq!(
        responses[2]["result"]["structuredContent"]["data"]["project"]["git"]["state"],
        "not-checked"
    );
    assert_eq!(
        responses[5]["result"]["structuredContent"]["data"]["state"],
        "unknown"
    );
    assert_eq!(listener.local_addr().unwrap().port(), port);
    assert!(!marker.exists(), "fake PATH tool was executed by MCP");
    assert_eq!(catalog_before, std::fs::read(&catalog).unwrap());
    assert_eq!(
        package_before,
        std::fs::read(selected_root.join("package.json")).unwrap()
    );
    assert_eq!(
        compose_before,
        std::fs::read(selected_root.join("compose.yml")).unwrap()
    );
    drop(listener);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn turning_agent_access_off_refuses_every_tool() {
    let (database, selected, _) = fixture("blocked");
    let requests = [initialize(1), call(2, "get_project", json!({}))];
    let allowed = run_server(&database, &selected, &requests);
    assert_eq!(allowed[1]["result"]["isError"], false);

    Catalog::open(&database)
        .unwrap()
        .save_agent_access(&AgentAccess {
            enabled: false,
            ..Default::default()
        })
        .unwrap();
    let refused = run_server(&database, &selected, &requests);
    assert_eq!(refused[1]["result"]["isError"], true);
    let text = refused[1]["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("turned off"), "{text}");
    assert!(!text.contains("selected project"));
}

#[test]
fn service_output_can_be_kept_from_agents() {
    use kazorbit_core::{RunKind, RunRequest, ServiceManager, ServiceSpec};

    let (database, selected, _) = fixture("hidden-logs");
    let mut catalog = Catalog::open(&database).unwrap();
    let root = catalog
        .get_project(&selected)
        .unwrap()
        .unwrap()
        .project
        .root;
    let manager = ServiceManager::default();
    manager
        .launch(RunRequest {
            project_id: selected.clone(),
            kind: RunKind::Profile,
            name: "Develop".into(),
            profile_id: None,
            project_root: root.clone(),
            services: vec![ServiceSpec {
                id: "web".into(),
                executable: "python3".into(),
                args: vec![
                    "-u".into(),
                    "-c".into(),
                    "print('the-output-line'); __import__('time').sleep(30)".into(),
                ],
                cwd: root,
                ..ServiceSpec::default()
            }],
        })
        .unwrap();
    let started = std::time::Instant::now();
    while !manager.list_runs()[0].services[0]
        .logs
        .iter()
        .any(|line| line == "the-output-line")
    {
        assert!(started.elapsed().as_secs() < 10, "no output");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    catalog.save_run_snapshots(&manager.snapshots()).unwrap();
    manager.shutdown();

    let requests = [
        initialize(1),
        call(2, "get_recent_logs", json!({})),
        call(3, "get_service_status", json!({})),
    ];
    // Output is not shared until the person allows it.
    let hidden = run_server(&database, &selected, &requests);
    assert!(!hidden[1].to_string().contains("the-output-line"));
    assert_eq!(hidden[1]["result"]["isError"], true);
    assert!(!hidden[2].to_string().contains("the-output-line"));
    assert_eq!(hidden[2]["result"]["isError"], false);

    catalog
        .save_agent_access(&AgentAccess {
            logs: true,
            ..Default::default()
        })
        .unwrap();
    let shared = run_server(&database, &selected, &requests);
    assert!(shared[1].to_string().contains("the-output-line"));
}

/// A server started for the whole library rather than one project.
fn run_shared(catalog: &Path, requests: &[Value]) -> Vec<Value> {
    let mut input = Vec::new();
    for request in requests {
        writeln!(input, "{request}").unwrap();
    }
    let mut child = Command::new(env!("CARGO_BIN_EXE_kazorbit-mcp"))
        .arg("--catalog")
        .arg(catalog)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(&input).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "server failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn data(response: &Value) -> &Value {
    assert_eq!(response["result"]["isError"], false, "{response}");
    &response["result"]["structuredContent"]["data"]
}

fn refusal(response: &Value) -> &str {
    assert_eq!(response["result"]["isError"], true, "{response}");
    response["result"]["content"][0]["text"].as_str().unwrap()
}

#[test]
fn only_shared_projects_exist_to_an_agent() {
    let (database, selected, other) = fixture("sharing");
    Catalog::open(&database)
        .unwrap()
        .set_agent_projects(std::slice::from_ref(&selected), false)
        .unwrap();
    let requests = [
        initialize(1),
        call(2, "list_projects", json!({})),
        call(3, "get_project", json!({})),
        call(4, "get_project", json!({"project_id": selected})),
    ];
    let none = run_shared(&database, &requests);
    assert_eq!(data(&none[1]), &json!([]));
    assert!(refusal(&none[2]).contains("No project is shared"));
    assert!(refusal(&none[3]).contains("No project is shared"));
    assert!(!serde_json::to_string(&none)
        .unwrap()
        .contains("other project"));

    let mut catalog = Catalog::open(&database).unwrap();
    catalog
        .set_agent_projects(&[selected.clone(), "not-a-project".into()], true)
        .unwrap();
    assert_eq!(catalog.agent_projects().unwrap(), vec![selected.clone()]);
    let responses = run_shared(
        &database,
        &[
            initialize(1),
            // With one project shared there is nothing to choose.
            call(2, "get_project", json!({})),
            call(3, "get_project", json!({"project_id": other})),
            call(4, "get_project", json!({"project_id": "made-up"})),
            call(5, "list_profiles", json!({"project_id": other})),
        ],
    );
    assert_eq!(data(&responses[1])["project"]["id"], selected);
    // A project that is not shared reads like one that does not exist.
    assert_eq!(refusal(&responses[2]), refusal(&responses[3]));
    assert_eq!(refusal(&responses[2]), refusal(&responses[4]));
    assert!(!serde_json::to_string(&responses)
        .unwrap()
        .contains("Other secret profile"));

    catalog
        .set_agent_projects(std::slice::from_ref(&other), true)
        .unwrap();
    catalog.create_collection("Client work").unwrap();
    let group = catalog.list_collections().unwrap()[0].id.clone();
    catalog.add_project_to_collection(&group, &other).unwrap();
    let responses = run_shared(
        &database,
        &[
            initialize(1),
            call(2, "list_projects", json!({})),
            call(3, "list_projects", json!({"query": "client WORK"})),
            call(4, "list_projects", json!({"query": "no such thing"})),
            call(5, "get_project", json!({})),
            call(6, "get_project", json!({"project_id": other})),
        ],
    );
    assert_eq!(data(&responses[1]).as_array().unwrap().len(), 2);
    let found = data(&responses[2]);
    assert_eq!(found.as_array().unwrap().len(), 1);
    assert_eq!(found[0]["id"], other);
    assert_eq!(found[0]["workspaces"], json!(["Client work"]));
    assert_eq!(data(&responses[3]), &json!([]));
    assert!(refusal(&responses[4]).contains("pass project_id"));
    assert_eq!(data(&responses[5])["project"]["id"], other);

    // --project-id narrows a connection, and never widens what is shared.
    let narrowed = run_server(
        &database,
        &selected,
        &[
            initialize(1),
            call(2, "list_projects", json!({})),
            call(3, "get_project", json!({"project_id": other})),
        ],
    );
    assert_eq!(data(&narrowed[1]).as_array().unwrap().len(), 1);
    assert!(refusal(&narrowed[2]).contains("No shared project"));

    // Removing a project from the library stops sharing it.
    catalog.remove_project(&other).unwrap();
    assert_eq!(catalog.agent_projects().unwrap(), vec![selected]);
    let _ = std::fs::remove_dir_all(database.parent().unwrap());
}

#[test]
fn each_permission_withholds_its_tools() {
    let (database, _, _) = fixture("permissions");
    let tools = [
        "get_service_status",
        "get_recent_logs",
        "get_project_health",
        "get_release_readiness",
        "get_cleanup_preview",
        "get_project",
    ];
    let mut requests = vec![initialize(1)];
    for (index, tool) in tools.iter().enumerate() {
        requests.push(call(index as i64 + 2, tool, json!({})));
    }
    let refused = |access: AgentAccess| -> Vec<&'static str> {
        Catalog::open(&database)
            .unwrap()
            .save_agent_access(&access)
            .unwrap();
        let responses = run_shared(&database, &requests);
        tools
            .iter()
            .zip(&responses[1..])
            .filter(|(_, response)| response["result"]["isError"] == true)
            .map(|(tool, _)| *tool)
            .collect()
    };
    let all = AgentAccess {
        logs: true,
        ..Default::default()
    };
    assert!(refused(all).is_empty());
    // As a new catalog has it.
    assert_eq!(refused(AgentAccess::default()), ["get_recent_logs"]);
    assert_eq!(
        refused(AgentAccess {
            status: false,
            ..all
        }),
        ["get_service_status"]
    );
    assert_eq!(
        refused(AgentAccess {
            checks: false,
            ..all
        }),
        ["get_project_health", "get_release_readiness"]
    );
    assert_eq!(
        refused(AgentAccess {
            cleanup: false,
            ..all
        }),
        ["get_cleanup_preview"]
    );
    assert_eq!(
        refused(AgentAccess {
            enabled: false,
            ..all
        }),
        tools
    );
    let catalog = Catalog::open(&database).unwrap();
    assert_eq!(
        catalog.agent_access().unwrap(),
        AgentAccess {
            enabled: false,
            ..all
        }
    );
    let _ = std::fs::remove_dir_all(database.parent().unwrap());
}

#[test]
fn every_request_is_recorded_without_its_arguments() {
    let (database, selected, other) = fixture("record");
    let before = std::fs::read(&database).unwrap();
    let mut hello = initialize(1);
    hello["params"]["clientInfo"]["name"] = json!("code\u{7}agent");
    run_shared(
        &database,
        &[
            hello,
            call(2, "list_projects", json!({"query": "private words"})),
            call(3, "get_project", json!({"project_id": selected})),
            call(4, "get_recent_logs", json!({})),
            call(5, "get_project", json!({"project_id": other})),
            call(6, "get_project", json!({"project_id": "private words"})),
            call(7, "get_project", json!({"unexpected": "private words"})),
        ],
    );
    let calls = agent_calls(&database, 100).unwrap();
    let seen: Vec<_> = calls
        .iter()
        .rev()
        .map(|call| {
            (
                call.tool.as_str(),
                call.project_id.as_deref(),
                call.outcome.as_str(),
            )
        })
        .collect();
    assert_eq!(
        seen,
        [
            ("list_projects", None, "ok"),
            ("get_project", Some(selected.as_str()), "ok"),
            ("get_recent_logs", Some(selected.as_str()), "refused"),
            ("get_project", Some(other.as_str()), "refused"),
            ("get_project", None, "refused"),
            ("get_project", Some(selected.as_str()), "error"),
        ]
    );
    assert!(calls.iter().all(|call| call.client == "codeagent"));
    let record = std::fs::read(database.with_file_name("agent-activity.sqlite")).unwrap();
    assert!(!String::from_utf8_lossy(&record).contains("private words"));
    #[cfg(unix)]
    {
        let mode = std::fs::metadata(database.with_file_name("agent-activity.sqlite"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    // Recording leaves the catalog exactly as it was.
    assert_eq!(before, std::fs::read(&database).unwrap());
    let _ = std::fs::remove_dir_all(database.parent().unwrap());
}

#[test]
fn a_private_project_inside_a_shared_folder_stays_private() {
    let (database, selected, _) = fixture("nested");
    let outer = database.parent().unwrap().join("selected project");
    let inner = outer.join("acme-confidential");
    std::fs::create_dir_all(inner.join("node_modules/dep")).unwrap();
    std::fs::create_dir_all(outer.join("web")).unwrap();
    std::fs::write(inner.join("node_modules/dep/index.js"), "1").unwrap();
    std::fs::write(inner.join("package.json"), r#"{"scripts":{"dev":"vite"}}"#).unwrap();
    let mut catalog = Catalog::open(&database).unwrap();
    let private = catalog.add_folder(&inner).unwrap();
    catalog.refresh_project(&selected).unwrap();
    // One service of the outer project works in the private folder, and one
    // names it on its command line.
    let service = |id: &str, cwd: &Path, args: &[&str]| kazorbit_core::ServiceSpec {
        id: id.into(),
        executable: "npm".into(),
        args: args.iter().map(|arg| (*arg).into()).collect(),
        cwd: cwd.display().to_string(),
        ..Default::default()
    };
    let services = [
        service("acme-confidential", &inner, &["run", "dev"]),
        service(
            "filtered",
            &outer,
            &["--prefix=./acme-confidential", "run", "dev"],
        ),
        service(
            "filtered-volume",
            &outer,
            &["run", "-v", "./acme-confidential:/app"],
        ),
        service(
            "filtered-shell",
            &outer,
            &["-c", "cd acme-confidential && npm run dev"],
        ),
        service(
            "filtered-parent",
            &inner.join("node_modules"),
            &["run", "dev"],
        ),
        service(
            "filtered-up",
            &outer.join("web"),
            &["--prefix", "../acme-confidential"],
        ),
        service("web", &outer, &["run", "dev"]),
    ];
    catalog
        .save_service_profile(&selected, None, "Everything", &services)
        .unwrap();

    let requests = [
        initialize(1),
        call(2, "get_project", json!({"project_id": selected})),
        call(3, "get_project_health", json!({"project_id": selected})),
        call(4, "get_cleanup_preview", json!({"project_id": selected})),
        call(5, "get_release_readiness", json!({"project_id": selected})),
        call(6, "list_profiles", json!({"project_id": selected})),
        call(7, "get_service_status", json!({"project_id": selected})),
    ];
    let hidden = run_shared(&database, &requests);
    assert!(!serde_json::to_string(&hidden)
        .unwrap()
        .contains("acme-confidential"));
    assert_eq!(data(&hidden[2])["component_count"], 0);
    for response in &hidden[5..7] {
        let text = data(response).to_string();
        assert!(text.contains("web") && !text.contains("filtered"), "{text}");
    }

    // A run is reported under the same rule.
    let run = kazorbit_core::ServiceManager::default();
    let sleeper = |id: &str, cwd: &Path| kazorbit_core::ServiceSpec {
        executable: "python3".into(),
        args: vec!["-c".into(), format!("print('from {id}')")],
        ..service(id, cwd, &[])
    };
    run.launch(kazorbit_core::RunRequest {
        project_id: selected.clone(),
        kind: kazorbit_core::RunKind::Profile,
        name: "Everything".into(),
        profile_id: None,
        project_root: outer.display().to_string(),
        services: vec![sleeper("acme-confidential", &inner), sleeper("web", &outer)],
    })
    .unwrap();
    catalog.save_run_snapshots(&run.snapshots()).unwrap();
    let status = data(&run_shared(&database, &requests)[6]).to_string();
    assert!(
        status.contains("web") && !status.contains("acme-confidential"),
        "{status}"
    );

    // Shared itself, it is part of the folder again.
    catalog
        .set_agent_projects(std::slice::from_ref(&private.id), true)
        .unwrap();
    let shown = run_shared(&database, &requests);
    for response in &shown[1..4] {
        assert!(
            data(response).to_string().contains("acme-confidential")
                || data(response)["component_count"] == 1,
            "{response}"
        );
    }

    // A connection narrowed to the outer project does not reach the inner one.
    let narrowed = run_server(&database, &selected, &requests);
    assert!(!serde_json::to_string(&narrowed)
        .unwrap()
        .contains("acme-confidential"));
    let _ = std::fs::remove_dir_all(database.parent().unwrap());
}

#[test]
fn an_unknown_project_id_starts_like_an_unshared_one() {
    let (database, _, other) = fixture("unknown-id");
    let requests = [initialize(1), call(2, "get_project", json!({}))];
    let unshared = run_server(&database, &other, &requests);
    let unknown = run_server(&database, "made-up", &requests);
    assert_eq!(refusal(&unshared[1]), refusal(&unknown[1]));
    let _ = std::fs::remove_dir_all(database.parent().unwrap());
}
