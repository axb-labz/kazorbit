use super::*;
use std::fs;
use std::os::unix::fs::PermissionsExt;

#[cfg(unix)]
#[test]
fn a_child_left_behind_by_a_tool_does_not_hold_the_check() {
    use std::os::unix::fs::PermissionsExt;
    let path = std::env::temp_dir().join(format!("kazorbit-probe-child-{}", std::process::id()));
    std::fs::write(&path, "#!/bin/sh\necho tool 1.2.3\nsleep 60 &\n").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    let started = Instant::now();
    let found = probe_executable(&path, "tool");
    std::fs::remove_file(&path).unwrap();
    assert_eq!(found, ToolProbe::Available(Some("version 1.2.3".into())));
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn tool_probe_distinguishes_failed_and_timed_out() {
    let root = std::env::temp_dir().join(crate::unique_id("doctor-probes"));
    fs::create_dir_all(&root).unwrap();
    let run = |name: &str, body: &str| {
        let path = root.join(name);
        fs::write(&path, body).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        probe_executable(&path, name)
    };
    assert_eq!(run("failed", "#!/bin/sh\nexit 7\n"), ToolProbe::Failed);
    assert_eq!(
        run("slow", "#!/bin/sh\nexec sleep 30\n"),
        ToolProbe::TimedOut
    );
    assert_eq!(tool_probe("kazorbit-no-such-tool"), ToolProbe::Missing);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_port_held_by_the_projects_own_server_is_not_a_clash() {
    let root = std::env::temp_dir().join(crate::unique_id("doctor-ports"));
    let other = std::env::temp_dir().join(crate::unique_id("doctor-ports-other"));
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(&other).unwrap();
    let port = std::net::TcpListener::bind(("127.0.0.1", 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let package = serde_json::json!({"scripts": {"dev": format!("vite --port {port}")}});
    let listen = format!(
        "import socket,sys,time\ns=socket.socket()\ns.setsockopt(socket.SOL_SOCKET,socket.SO_REUSEADDR,1)\ns.bind(('127.0.0.1',{port}))\ns.listen()\nprint(flush=True)\ntime.sleep(30)"
    );
    let serve = |cwd: &Path| {
        let mut child = Command::new("python3")
            .args(["-c", &listen])
            .current_dir(cwd)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut ready = [0];
        child.stdout.take().unwrap().read_exact(&mut ready).unwrap();
        child
    };
    let check = || {
        ports_check(
            &fs::canonicalize(&root).unwrap(),
            ProbeMode::Runtime,
            Some(&package),
        )
    };

    let mut own = serve(&root);
    assert_eq!(check().state, "pass");
    own.kill().unwrap();
    own.wait().unwrap();

    let mut foreign = serve(&other);
    assert_eq!(check().state, "warn");
    foreign.kill().unwrap();
    foreign.wait().unwrap();
    fs::remove_dir_all(root).unwrap();
    fs::remove_dir_all(other).unwrap();
}

#[test]
fn versions_are_read_from_common_banners() {
    assert_eq!(version_in("v26.1.0\n"), Some("version 26.1.0".into()));
    assert_eq!(
        version_in("go version go1.22.3 linux/amd64"),
        Some("version 1.22.3".into())
    );
    assert_eq!(
        version_in("Docker version 29.1.0, build abc"),
        Some("version 29.1.0".into())
    );
}

#[test]
fn compose_ports_are_the_published_host_ports_only() {
    let compose = "services:\n  web:\n    ports:\n      - \"127.0.0.1:8080:80\"\n      - '${DB_PORT:-5433}:5432'\n      - 3000\n      - target: 80\n        published: \"9090\"\n    volumes:\n      - ./v1:/data2\n    environment:\n      - URL=postgres://u:p@db:5432/x\n  api:\n    ports: [\"4000:4000/tcp\"]\n";
    let mut ports = BTreeSet::new();
    compose_ports(compose, &mut ports);
    assert_eq!(
        ports.into_iter().collect::<Vec<_>>(),
        [4000, 5433, 8080, 9090]
    );
}

#[test]
fn environment_names_cover_list_and_export_forms() {
    let names =
        extract_env_names("export API_KEY=x\n  - DB_HOST=db\n  - TOKEN\nurl: ${PORT:-1}\n# NO=1\n");
    assert_eq!(
        names.into_iter().collect::<Vec<_>>(),
        ["API_KEY", "DB_HOST", "PORT", "TOKEN"]
    );
}
