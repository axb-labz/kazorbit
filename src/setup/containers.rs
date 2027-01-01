//! Suggestions for DDEV, Lando, Sail, Compose and Supabase.

use super::*;

pub(super) const DATABASE_PORTS: [u16; 7] = [1433, 3306, 5432, 6379, 9200, 11211, 27017];

/// Where the Supabase CLI serves its dashboard unless configured otherwise.
pub(super) const SUPABASE_STUDIO: &str = "http://127.0.0.1:54323";

pub(super) fn ddev(root: &Path) -> Option<Setup> {
    let config = text(root, ".ddev/config.yaml")?;
    let mut found = setup("ddev", "DDEV", "Run the site in containers with DDEV.");
    found.found.push(".ddev/config.yaml".into());

    let name = yaml_value(&config, "name").unwrap_or_else(|| crate::folder_name(root));
    let domain = yaml_value(&config, "project_tld").unwrap_or_else(|| "ddev.site".into());
    let port = yaml_value(&config, "router_https_port")
        .and_then(|value| value.parse::<u16>().ok())
        .filter(|port| *port != 443)
        .map(|port| format!(":{port}"))
        .unwrap_or_default();
    let url = host_name(&name).map(|name| format!("https://{name}.{domain}{port}"));
    let url = url.filter(|url| crate::desktop::is_local_url(url));
    found
        .services
        .push(background("ddev", root, "ddev", &["start"], &["stop"], url));

    if yaml_block(&config, "hooks").contains("exec-host") {
        found.notes.push(
            "This project has DDEV hooks that run commands on your computer when it starts.".into(),
        );
    }

    if let Some((script, body)) = dev_script(root) {
        let manager = package_manager(root);
        let port = dev_port(root, &body).unwrap_or(5173);
        let daemons = yaml_block(&config, "web_extra_daemons");
        let exposed = yaml_block(&config, "web_extra_exposed_ports");
        if daemons.contains("vite") || daemons.contains("run dev") {
            found
                .notes
                .push("DDEV already runs your dev server itself (web_extra_daemons).".into());
        } else if exposed.contains(&port.to_string()) {
            found.services.push(after(
                process(
                    "dev-server",
                    root,
                    "ddev",
                    &["exec", &manager, "run", &script],
                    None,
                ),
                "ddev",
            ));
            found.notes.push(
                "The dev server runs inside DDEV. Stopping it alone may leave it running until DDEV stops."
                    .into(),
            );
        } else {
            found.services.push(after(
                process(
                    "dev-server",
                    root,
                    &manager,
                    &["run", &script],
                    dev_port(root, &body),
                ),
                "ddev",
            ));
            found.notes.push(format!(
                "The dev server runs on your computer. If the site cannot load its assets, DDEV can run it instead: add port {port} under web_extra_exposed_ports, then detect again."
            ));
        }
        found.found.push(format!("package.json → {script}"));
    }
    Some(found)
}

pub(super) fn lando(root: &Path) -> Option<Setup> {
    let config = text(root, ".lando.yml")?;
    let mut found = setup("lando", "Lando", "Run the site in containers with Lando.");
    found.found.push(".lando.yml".into());
    let url = yaml_value(&config, "name")
        .and_then(|name| host_name(&name))
        .map(|name| format!("https://{name}.lndo.site"));
    found.services.push(background(
        "lando",
        root,
        "lando",
        &["start"],
        &["stop"],
        url,
    ));
    Some(found)
}

pub(super) fn compose_file(root: &Path) -> Option<(&'static str, String)> {
    crate::COMPOSE_FILES
        .into_iter()
        .find_map(|name| Some((name, text(root, name)?)))
}

/// Host ports published by a Compose file, in the short `ports:` syntax.
pub(super) fn published_ports(compose: &str) -> Vec<u16> {
    let mut ports = Vec::new();
    let mut block: Option<usize> = None;
    for line in compose.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        if trimmed == "ports:" {
            block = Some(indent);
            continue;
        }
        let Some(start) = block else { continue };
        let Some(entry) = trimmed.strip_prefix("- ").filter(|_| indent >= start) else {
            block = None;
            continue;
        };
        let entry = entry.split(" #").next().unwrap_or_default().trim();
        let entry = entry.trim_matches(|c| c == '"' || c == '\'');
        let entry = with_defaults(entry);
        let parts: Vec<&str> = entry
            .split('/')
            .next()
            .unwrap_or_default()
            .split(':')
            .collect();
        let host = match parts.as_slice() {
            [host, _] => Some(*host),
            [.., host, _] => Some(*host),
            _ => None,
        };
        ports.extend(host.and_then(|host| host.parse::<u16>().ok()));
    }
    ports
}

/// Replace `${NAME:-value}` with its default, so the value can be read without
/// looking at the environment.
pub(super) fn with_defaults(entry: &str) -> String {
    let mut out = String::new();
    let mut rest = entry;
    while let Some(start) = rest.find("${") {
        let Some(length) = rest[start..].find('}') else {
            break;
        };
        out.push_str(&rest[..start]);
        let inside = &rest[start + 2..start + length];
        if let Some((_, default)) = inside.split_once(":-").or_else(|| inside.split_once('-')) {
            out.push_str(default);
        }
        rest = &rest[start + length + 1..];
    }
    out.push_str(rest);
    out
}

pub(super) fn web_url(ports: &[u16]) -> Option<String> {
    ports
        .iter()
        .find(|port| !DATABASE_PORTS.contains(port))
        .map(|port| match port {
            80 => "http://localhost".to_string(),
            _ => format!("http://localhost:{port}"),
        })
}

pub(super) fn sail(root: &Path) -> Option<Setup> {
    // `vendor/bin/sail` is a Bash script; on Windows the plain Compose setup is
    // offered instead.
    if cfg!(windows) {
        return None;
    }
    let (file, compose) = compose_file(root)?;
    let required = read_json(&root.join("composer.json")).is_some_and(|value| {
        ["require", "require-dev"].iter().any(|field| {
            value
                .get(field)
                .and_then(serde_json::Value::as_object)
                .is_some_and(|all| all.contains_key("laravel/sail"))
        })
    });
    // Sail is a default Laravel dependency; only a Sail compose file means it is used.
    if !required || !(compose.contains("laravel.test") || compose.contains("vendor/laravel/sail")) {
        return None;
    }
    let mut found = setup(
        "sail",
        "Laravel Sail",
        "Run Laravel in containers with Sail.",
    );
    found.found.push(file.into());
    found.found.push("composer.json → laravel/sail".into());
    found.services.push(background(
        "sail",
        root,
        "vendor/bin/sail",
        &["up", "-d"],
        &["stop"],
        web_url(&published_ports(&compose)).or_else(|| Some("http://localhost".into())),
    ));
    if let Some((script, _)) = dev_script(root) {
        let manager = package_manager(root);
        found.services.push(after(
            process(
                "dev-server",
                root,
                "vendor/bin/sail",
                &[&manager, "run", &script],
                None,
            ),
            "sail",
        ));
    }
    found
        .notes
        .push("vendor/bin/sail is a script installed in this project by Composer.".into());
    Some(found)
}

pub(super) fn compose(root: &Path) -> Option<Setup> {
    let (file, content) = compose_file(root)?;
    let mut found = setup(
        "compose",
        "Docker Compose",
        "Start the containers in the Compose file.",
    );
    found.found.push(file.into());
    let mut service = process("compose", root, "docker", &["compose", "up"], None);
    service.stop = Some(command("docker", &["compose", "stop"]));
    service.url = web_url(&published_ports(&content));
    found.services.push(service);
    Some(found)
}

/// Supabase sits beside an app rather than replacing it.
pub(super) fn add_supabase(root: &Path, setups: &mut Vec<Setup>) {
    if !has(root, "supabase/config.toml") {
        return;
    }
    let local = runnable(&root.join("node_modules/.bin/supabase")).is_some();
    let (program, prefix): (&str, &[&str]) = if find_on_path("supabase").is_none() && local {
        ("npx", &["--no-install", "supabase"])
    } else {
        ("supabase", &[])
    };
    let args = |action: &'static str| {
        let mut args = prefix.to_vec();
        args.push(action);
        args
    };
    let database = background(
        "supabase",
        root,
        program,
        &args("start"),
        &args("stop"),
        Some(SUPABASE_STUDIO.into()),
    );
    if let Some(found) = setups.iter_mut().find(|setup| setup.id == "local") {
        found.found.push("supabase/config.toml".into());
        for service in &mut found.services {
            service.depends_on.push("supabase".into());
        }
        found.services.insert(0, database);
    } else {
        let mut found = setup("supabase", "Supabase", "Run the local Supabase stack.");
        found.found.push("supabase/config.toml".into());
        found.services.push(database);
        setups.push(found);
    }
}
