use super::*;

fn fixture(files: &[(&str, &str)]) -> PathBuf {
    let root = std::env::temp_dir().join(unique_id("workshop"));
    fs::create_dir_all(&root).unwrap();
    for (path, content) in files {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }
    fs::canonicalize(root).unwrap()
}
fn read(path: PathBuf) -> String {
    fs::read_to_string(path).unwrap()
}

#[test]
fn environment_names_are_compared_and_repaired_without_values() {
    let root = fixture(&[
        (".env.example", "APP_KEY=\nDB_HOST=localhost\n# NOTE=x\n"),
        (
            ".env",
            "export DB_HOST=db.internal\nSTRIPE_KEY=sk_live_value",
        ),
    ]);
    let found = env_report(&root).unwrap().remove(0);
    assert_eq!(found.missing, ["APP_KEY"]);
    assert_eq!(found.undocumented, ["STRIPE_KEY"]);
    assert!(!serde_json::to_string(&found).unwrap().contains("sk_live"));

    env_fix(&root, "", EnvFix::Document).unwrap();
    env_fix(&root, "", EnvFix::AddMissing).unwrap();
    let example = read(root.join(".env.example"));
    assert!(example.ends_with("STRIPE_KEY=\n") && !example.contains("sk_live"));
    assert!(read(root.join(".env")).ends_with("sk_live_value\nAPP_KEY=\n"));
    assert!(
        env_fix(&root, "", EnvFix::Create).is_err(),
        "never overwrites"
    );
    assert!(env_fix(&root, "../", EnvFix::Create).is_err());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn further_lines_of_a_value_are_never_read_as_names() {
    let secret = "PEM=\"-----BEGIN KEY-----\nabc\nc2VjcmV0cw==\n-----END KEY-----\"\nRAW=-----BEGIN KEY-----\nZm9v=\n-----END KEY-----\nAFTER=1\nONE='x\ny='\nLAST=\"a \\\" b\nstill=\"\nEND=2\n";
    assert_eq!(
        assigned(secret),
        ["PEM", "RAW", "AFTER", "ONE", "LAST", "END"]
    );
}

#[test]
fn an_unreadable_env_file_is_never_taken_for_an_empty_one() {
    let root = fixture(&[
        (".env.example", "DB_PASSWORD=\n"),
        (".env", "\u{feff}DB_PASSWORD=real\n"),
    ]);
    let found = env_report(&root).unwrap().remove(0);
    assert!(found.missing.is_empty(), "a byte order mark hides nothing");

    fs::write(root.join(".env"), b"DB_PASSWORD=caf\xe9\n").unwrap();
    let found = env_report(&root).unwrap().remove(0);
    assert_eq!(found.unreadable, [".env"]);
    assert!(found.missing.is_empty() && found.undocumented.is_empty());
    assert!(env_fix(&root, "", EnvFix::AddMissing).is_err());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_release_file_is_added_once() {
    let root = fixture(&[("package.json", "{}")]);
    add_release_file(&root, "README.md").unwrap();
    assert!(!read(root.join("README.md")).is_empty());
    assert!(add_release_file(&root, "README.md").is_err());
    assert!(add_release_file(&root, "../x").is_err());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_template_leaves_out_secrets_and_dependencies() {
    let source = fixture(&[
        ("src/main.js", "x"),
        (".env", "A=secret"),
        (".env.example", "A="),
        ("node_modules/a/index.js", "x"),
        (".git/config", "x"),
        ("certs/server.pem", "x"),
        ("certs/Other.PEM", "x"),
        ("prod.env", "x"),
        ("docker/app.ENV", "x"),
        (".envrc", "x"),
        (".dev.vars", "x"),
        ("infra/terraform.tfstate", "x"),
        ("infra/secrets.tfvars", "x"),
        ("credentials.json", "x"),
        ("package.json", "{}"),
        ("dist/app.js", "x"),
        ("scripts/build/release.sh", "x"),
    ]);
    let store = fixture(&[]);
    let saved = save_template(&store, &source, "Starter").unwrap();
    assert_eq!(saved.files, 4);
    assert!(save_template(&store, &source, "starter").is_err());

    let parent = fixture(&[]);
    let made = create_from_template(&store, &saved.id, &parent, "next-one").unwrap();
    assert!(made.join("src/main.js").is_file() && made.join(".env.example").is_file());
    assert!(
        made.join("scripts/build/release.sh").is_file(),
        "own source"
    );
    for absent in [
        ".env",
        "node_modules",
        ".git",
        "certs/server.pem",
        "certs/Other.PEM",
        "prod.env",
        "docker/app.ENV",
        ".envrc",
        ".dev.vars",
        "infra/terraform.tfstate",
        "infra/secrets.tfvars",
        "credentials.json",
        "dist",
    ] {
        assert!(!made.join(absent).exists(), "{absent}");
    }
    delete_template(&store, &saved.id).unwrap();
    assert!(list_templates(&store).is_empty());
    for dir in [source, store, parent] {
        fs::remove_dir_all(dir).unwrap();
    }
}
