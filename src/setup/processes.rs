//! Suggestions from a Procfile, Composer or the project's own tools.

use super::*;

pub(super) fn procfile(root: &Path) -> Option<Setup> {
    let (file, content) = ["Procfile.dev", "Procfile"]
        .into_iter()
        .find_map(|name| Some((name, text(root, name)?)))?;
    let mut found = setup(
        "procfile",
        file,
        "Run the processes the project lists in its Procfile.",
    );
    found.found.push(file.into());
    let mut skipped = Vec::new();
    for line in content.lines().take(40) {
        let Some((name, line)) = line.split_once(':') else {
            continue;
        };
        let name = name.trim();
        if name.is_empty() || name.starts_with('#') {
            continue;
        }
        // Quoting, variables and pipes need a shell, which Kazorbit does not use.
        // A release line runs once at deploy time, often to migrate a database.
        let words: Vec<&str> = line.split_whitespace().collect();
        let plain = !line.contains(['"', '\'', ';', '|', '&', '<', '>', '`', '$'])
            && words.first().is_some_and(|word| !word.contains('='))
            && name != "release"
            && words.iter().all(|word| !word.contains("migrate"));
        let service =
            plain.then(|| process(name, root, words[0], &words[1..], script_port(line.trim())));
        match service.filter(|service| validate_service_spec(service).is_ok()) {
            Some(service) if found.services.iter().all(|s| s.id != service.id) => {
                found.services.push(service)
            }
            _ => skipped.push(name.to_string()),
        }
    }
    if !skipped.is_empty() {
        found.notes.push(format!(
            "Left out because they need a shell or are not allowed: {}.",
            skipped.join(", ")
        ));
    }
    (!found.services.is_empty()).then_some(found)
}

pub(super) fn composer_dev(root: &Path) -> Option<Setup> {
    let declared = read_json(&root.join("composer.json"))?;
    declared.get("scripts")?.get("dev")?;
    let mut found = setup(
        "composer-dev",
        "composer run dev",
        "One command that runs the project's own dev script.",
    );
    found.found.push("composer.json → scripts.dev".into());
    let port = has(root, "artisan").then_some(8000);
    found.services.push(process(
        "dev",
        root,
        "composer",
        // Composer otherwise stops a script after five minutes.
        &["run-script", "--timeout=0", "dev"],
        port,
    ));
    found
        .notes
        .push("It runs its processes together, so their output shares one log.".into());
    Some(found)
}

/// The framework's own dev server, run directly on this computer.
pub(super) fn local(root: &Path) -> Option<Setup> {
    let mut found = setup(
        "local",
        "On this computer",
        "Run the dev servers directly, without containers.",
    );
    let services = &mut found.services;
    let evidence = &mut found.found;
    let tauri = has(root, "src-tauri/tauri.conf.json")
        && package_scripts(root)
            .iter()
            .any(|(name, _)| name == "tauri");
    let rails = has(root, "bin/rails");
    if tauri {
        evidence.push("src-tauri/tauri.conf.json".into());
        services.push(process(
            "app",
            root,
            &package_manager(root),
            &["run", "tauri", "dev"],
            None,
        ));
    } else {
        if has(root, "artisan") {
            evidence.push("artisan".into());
            services.push(process(
                "backend",
                root,
                "php",
                &["artisan", "serve"],
                Some(8000),
            ));
        } else if has(root, "manage.py") {
            evidence.push("manage.py".into());
            services.push(process(
                "backend",
                root,
                &scripts::python(root),
                &["manage.py", "runserver"],
                Some(8000),
            ));
        } else if rails && cfg!(windows) {
            // Windows does not read the `#!` line, so Ruby is named.
            evidence.push("bin/rails".into());
            let server = &["bin/rails", "server"];
            services.push(process("web", root, "ruby", server, Some(3000)));
        } else if rails && has(root, "bin/dev") {
            evidence.push("bin/dev".into());
            services.push(process("web", root, "bin/dev", &[], Some(3000)));
        } else if rails {
            evidence.push("bin/rails".into());
            services.push(process("web", root, "bin/rails", &["server"], Some(3000)));
        }
        if !(rails && has(root, "bin/dev") && !cfg!(windows)) {
            if let Some(service) = javascript_service(root, "web") {
                evidence.push(format!("package.json → {}", service.args.join(" ")));
                services.push(service);
            }
        }
        if services.is_empty() {
            for directory in scripts::javascript_directories(root) {
                let id = crate::folder_name(&directory);
                if services.iter().all(|s| s.id != id) {
                    if let Some(service) = javascript_service(&directory, &id) {
                        evidence.push(format!("{id}/package.json"));
                        services.push(service);
                    }
                }
            }
        }
    }
    if services.is_empty() {
        let programs = scripts::cargo_programs(root).unwrap_or_default();
        if let Some(program) = programs.first() {
            evidence.push("Cargo.toml".into());
            let mut args = vec!["run"];
            args.extend(program.iter().flat_map(|name| ["--bin", name]));
            services.push(process("app", root, "cargo", &args, None));
        } else if has(root, "pubspec.yaml") && root.join(std::env::consts::OS).is_dir() {
            evidence.push("pubspec.yaml".into());
            services.push(process(
                "app",
                root,
                "flutter",
                &["run", "-d", std::env::consts::OS],
                None,
            ));
        } else if has(root, "go.mod") && has(root, "main.go") {
            evidence.push("go.mod".into());
            services.push(process("app", root, "go", &["run", "."], None));
        }
    }
    (!found.services.is_empty()).then_some(found)
}
