//! Telling processes apart, and checking that a port is answering.

use super::*;

pub(super) fn identify_process(pid: u32) -> Option<ProcessIdentity> {
    let (executable, start_token) = platform::identify(pid)?;
    Some(ProcessIdentity {
        pid,
        executable: executable.to_string_lossy().into_owned(),
        start_token,
    })
}

/// Capture the executable and kernel start token used to guard restart recovery.
/// A PID alone is never sufficient because the operating system may reuse it.
pub fn capture_process_identity(pid: u32, executable: &Path) -> Option<ProcessIdentity> {
    let identity = identify_process(pid)?;
    let actual = platform::canonicalize(&identity.executable).ok()?;
    let expected = platform::canonicalize(executable).ok()?;
    (actual == expected).then(|| ProcessIdentity {
        executable: expected.to_string_lossy().into_owned(),
        ..identity
    })
}

pub fn verify_process_identity(identity: &ProcessIdentity) -> bool {
    let Some(current) = identify_process(identity.pid) else {
        return false;
    };
    current.start_token == identity.start_token
        && platform::canonicalize(&current.executable)
            .ok()
            .zip(platform::canonicalize(&identity.executable).ok())
            .is_some_and(|(actual, expected)| actual == expected)
}

/// Ready means something this service started is listening on the port and it
/// accepts a connection. Dev servers disagree about `localhost`, so a loopback
/// check tries both address families.
pub(super) fn port_ready(leader: u32, check: &ReadinessCheck, published_by_daemon: bool) -> bool {
    let listening = if published_by_daemon {
        platform::port_listening(check.port)
    } else {
        platform::tree_listens(leader, check.port)
    };
    if !listening {
        return false;
    }
    let Some(host) = readiness_address(&check.host) else {
        return false;
    };
    let mut hosts = vec![host];
    if host.is_loopback() {
        hosts = vec![Ipv4Addr::LOCALHOST.into(), Ipv6Addr::LOCALHOST.into()];
    }
    hosts.into_iter().any(|host| {
        TcpStream::connect_timeout(
            &SocketAddr::new(host, check.port),
            Duration::from_millis(200),
        )
        .is_ok()
    })
}

/// `localhost` or a literal address. Other names are refused so that a check never
/// depends on DNS.
pub(super) fn readiness_address(host: &str) -> Option<IpAddr> {
    if host.eq_ignore_ascii_case("localhost") {
        return Some(Ipv4Addr::LOCALHOST.into());
    }
    host.parse().ok()
}

pub(super) fn port_in_use_error(port: u16) -> CatalogError {
    invalid(format!(
        "port {port} is already in use; no unrelated process was stopped"
    ))
}
