use super::*;
use std::fs;
use std::path::PathBuf;

fn project(files: &[(&str, &str)]) -> PathBuf {
    let root = std::env::temp_dir().join(crate::unique_id("setup"));
    for (name, content) in files {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }
    root
}

fn lines(setup: &Setup) -> Vec<String> {
    setup
        .services
        .iter()
        .map(|s| format!("{}: {} {}", s.id, s.executable, s.args.join(" ")))
        .collect()
}

fn find<'a>(setups: &'a [Setup], id: &str) -> &'a Setup {
    setups
        .iter()
        .find(|setup| setup.id == id)
        .unwrap_or_else(|| panic!("no {id} setup in {setups:?}"))
}

const PACKAGE: &str = r#"{"scripts":{"dev":"vite","deploy":"rsync"}}"#;

#[test]
fn a_ddev_project_starts_and_stops_through_ddev() {
    let root = project(&[
        (
            ".ddev/config.yaml",
            "name: Shop_Front\ntype: laravel\n# hooks:\n#   - exec-host: no\n",
        ),
        ("artisan", "<?php"),
        ("package.json", PACKAGE),
    ]);
    let setups = detect_setups(&root);
    let ddev = find(&setups, "ddev");
    assert_eq!(lines(ddev), ["ddev: ddev start", "dev-server: npm run dev"]);
    let engine = &ddev.services[0];
    assert!(engine.background);
    assert_eq!(engine.stop, Some(command("ddev", &["stop"])));
    assert_eq!(engine.url.as_deref(), Some("https://shop-front.ddev.site"));
    assert_eq!(ddev.services[1].depends_on, ["ddev"]);
    assert!(!ddev.notes.iter().any(|note| note.contains("hooks")));
    // Running without DDEV stays available.
    assert_eq!(
        lines(find(&setups, "local")),
        ["backend: php artisan serve", "vite: npm run dev"]
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_ddev_dev_server_runs_where_the_config_exposes_it() {
    let root = project(&[
        (
            ".ddev/config.yaml",
            "name: shop\nhooks:\n  post-start:\n    - exec-host: ./seed\nweb_extra_exposed_ports:\n  - name: vite\n    container_port: 5173\n",
        ),
        ("package.json", PACKAGE),
    ]);
    let setups = detect_setups(&root);
    let ddev = find(&setups, "ddev");
    assert_eq!(
        lines(ddev),
        ["ddev: ddev start", "dev-server: ddev exec npm run dev"]
    );
    assert_eq!(ddev.services[1].port, None);
    assert!(ddev.notes.iter().any(|note| note.contains("hooks")));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn compose_ports_and_sail_are_read_from_the_compose_file() {
    assert_eq!(
        published_ports(
            "services:\n  web:\n    ports:\n      - \"127.0.0.1:8000:8000\"\n      - '${DB_PORT:-5432}:5432'\n    environment:\n      - A=1:2\n  other:\n    ports:\n    - 9000:80/tcp\n"
        ),
        [8000, 5432, 9000]
    );
    // Sail is a Bash script, so it is not offered on Windows.
    if cfg!(windows) {
        return;
    }
    let root = project(&[
        (
            "docker-compose.yml",
            "services:\n  laravel.test:\n    ports:\n      - '${APP_PORT:-80}:80'\n",
        ),
        ("composer.json", r#"{"require-dev":{"laravel/sail":"^1"}}"#),
    ]);
    let setups = detect_setups(&root);
    let sail = find(&setups, "sail");
    assert_eq!(lines(sail), ["sail: vendor/bin/sail up -d"]);
    assert_eq!(sail.services[0].url.as_deref(), Some("http://localhost"));
    assert!(!sail.ready, "vendor/bin/sail is not installed here");
    assert!(setups.iter().all(|setup| setup.id != "compose"));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_procfile_line_that_needs_a_shell_is_left_out() {
    let root = project(&[(
        "Procfile.dev",
        "web: bin/rails server -p 3001\nworker: sleep 1 && echo\n# note: x\nrelease: rails db:migrate\n",
    )]);
    let setups = detect_setups(&root);
    let found = find(&setups, "procfile");
    assert_eq!(lines(found), ["web: bin/rails server -p 3001"]);
    assert_eq!(found.services[0].port, Some(3001));
    assert!(found
        .notes
        .iter()
        .any(|note| note.contains("worker, release")));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_vite_config_decides_the_port_to_wait_for() {
    for (config, expected) in [
        ("export default { plugins: [] }", Some(5173)),
        ("export default { server: {\n  port: 4000,\n} }", Some(4000)),
        (
            "export default { server: { port: Number(process.env.PORT) } }",
            None,
        ),
        ("// port: 1\nexport default { transport: 'x' }", Some(5173)),
    ] {
        let root = project(&[("vite.config.ts", config)]);
        assert_eq!(dev_port(&root, "vite"), expected, "{config}");
        fs::remove_dir_all(root).unwrap();
    }
}

#[test]
fn script_ports_come_from_flags_or_framework_defaults() {
    assert_eq!(script_port("vite --port 4000"), Some(4000));
    assert_eq!(script_port("next dev -p=4100"), Some(4100));
    assert_eq!(script_port("next dev -p 3005"), Some(3005));
    assert_eq!(script_port("tsx watch src/index.ts"), None);
    assert_eq!(script_port("PORT=4000 next dev"), Some(4000));
    assert_eq!(script_port("cross-env PORT=4000 nuxt dev"), Some(4000));
    assert_eq!(script_port("next dev -p3001"), Some(3001));
    assert_eq!(script_port("tsc -p tsconfig.json && vite"), Some(5173));
    assert_eq!(script_port("vite preview"), Some(4173));
    // An option wins, and another command's port is not this one's.
    assert_eq!(script_port("PORT=4000 next dev -p 3001"), Some(3001));
    assert_eq!(script_port("PORT=4000 node api.js & next dev"), Some(3000));
    assert_eq!(script_port("export PORT=4000 && next dev"), Some(4000));
    assert_eq!(script_port("next build && next start -p 4000"), Some(4000));
    assert_eq!(script_port("next dev -p 3001 & next lint"), Some(3001));
    assert_eq!(script_port("astro dev & astro check --watch"), Some(4321));
    assert_eq!(
        script_port("export A=b && export PORT=3001 && next dev"),
        Some(3001)
    );
    assert_eq!(script_port("next dev & vite"), None);
    assert_eq!(script_port("vite build"), None);
    assert_eq!(script_port("vite --port 0"), None);
    assert_eq!(script_port("next dev -p %PORT%"), None);
    // A port that cannot be known is not guessed.
    assert_eq!(script_port("next dev --port $PORT"), None);
    assert_eq!(script_port("next dev -p $PORT"), None);
    assert_eq!(script_port("PORT=4000 vite"), None);
}

#[test]
fn other_frameworks_configs_decide_their_port_too() {
    for (file, config, script, expected) in [
        (
            "nuxt.config.ts",
            "devServer: { port: 4001 }",
            "nuxt dev",
            Some(4001),
        ),
        (
            "astro.config.mjs",
            "import x from 'y'",
            "astro dev",
            Some(4321),
        ),
        ("angular.json", r#"{"projects":{"a":{"architect":{"build":{"options":{}},"serve":{"options":{"port":4300}}}}}}"#, "ng serve", Some(4300)),
        // A port in the file can be for something else.
        (
            "nuxt.config.ts",
            "export default defineNuxtConfig({ runtimeConfig: { redis: { port: 6379 } } })",
            "nuxt dev",
            None,
        ),
        (
            "nuxt.config.ts",
            "export default { vite: { server: { hmr: { port: 24678 } } }, devServer: { host: '0.0.0.0' } }",
            "nuxt dev",
            Some(3000),
        ),
        (
            "astro.config.mjs",
            "export default { vite: { server: { hmr: { port: 24678 } } }, server: { port: 4400 } }",
            "astro dev",
            Some(4400),
        ),
        (
            "vite.config.ts",
            "export default { /* server: { port: 1 } */ server: { hmr: { port: 24678 }, open: '/}' } }",
            "vite",
            Some(5173),
        ),
        ("vite.config.ts", "export default { server: shared }", "vite", None),
        ("vite.config.ts", "export default { server: { host: true, port } }", "vite", None),
        ("vite.config.ts", "export default { a: /['\"]/,\n server: { port: 3001 } }", "vite", None),
        ("vite.config.ts", "export default { server: { a: /[{(]/, port: 3001 } }", "vite", None),
        ("vite.config.cjs", "module.exports = { server: { port: 3001 } }", "vite", Some(3001)),
        ("other.ts", "", "vite --config other.ts", None),
        ("web/index.html", "", "vite web", None),
        ("web/index.html", "", "cd web && vite", None),
        (".env", "PORT=3001", "react-scripts start", None),
        ("vite.config.ts", "export default { server: { ...shared } }", "vite", None),
        ("vite.config.ts", "export default { server: { port: base + 1 } }", "vite", None),
        (
            "vite.config.ts",
            "server: { port: 4000 }",
            "vite preview",
            None,
        ),
    ] {
        let root = project(&[(file, config)]);
        assert_eq!(dev_port(&root, script), expected, "{file}");
        fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(unix)]
#[test]
fn a_python_project_runs_with_its_own_environment() {
    let root = project(&[("manage.py", ""), (".venv/pyvenv.cfg", "home = /usr/bin\n")]);
    let root = crate::canonicalize(root).unwrap();
    assert_eq!(
        lines(find(&detect_setups(&root), "local")),
        ["backend: python3 manage.py runserver"]
    );
    // It links out of the project, as `python -m venv` makes it.
    fs::create_dir_all(root.join(".venv/bin")).unwrap();
    std::os::unix::fs::symlink("/bin/sh", root.join(".venv/bin/python")).unwrap();
    let python = root.join(".venv/bin/python");
    assert_eq!(
        lines(find(&detect_setups(&root), "local")),
        [format!("backend: {} manage.py runserver", python.display())]
    );
    for typed in [".venv/bin/python", python.to_str().unwrap()] {
        assert_eq!(
            crate::supervise::resolve_executable(typed, &root, &root).unwrap(),
            python
        );
    }
    fs::remove_dir_all(root).unwrap();
}
