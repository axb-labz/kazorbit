//! Backup and restore fidelity, refusals and hostile archives, on disposable
//! fixtures under Cargo's temporary directory.
#![cfg(any(target_os = "linux", target_os = "macos"))]

use kazorbit_core::{
    create_archive, discover_interrupted_archives, restore_archive, verify_archive,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    ffi::OsStr,
    fs,
    os::unix::{
        ffi::OsStrExt,
        fs::{symlink, MetadataExt, PermissionsExt},
    },
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, SystemTime},
};

struct Fixture(PathBuf);
impl Fixture {
    fn new(name: &str) -> Self {
        let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("archive-{name}-{}", std::process::id()));
        remove(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn dir(&self, rel: &str) -> PathBuf {
        let path = self.0.join(rel);
        fs::create_dir_all(&path).unwrap();
        path
    }
    fn path(&self, rel: &str) -> PathBuf {
        self.0.join(rel)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        remove(&self.0);
    }
}
/// Removes a fixture even when it holds read-only folders.
fn remove(path: &Path) {
    fn unlock(path: &Path) {
        if fs::symlink_metadata(path).is_ok_and(|m| m.is_dir()) {
            let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o700));
            for entry in fs::read_dir(path).into_iter().flatten().flatten() {
                unlock(&entry.path());
            }
        }
    }
    unlock(path);
    let _ = fs::remove_dir_all(path);
}

#[derive(Debug, PartialEq)]
enum Entry {
    Dir(u32, i64, i64),
    File(u32, i64, i64, Vec<u8>),
    Link(PathBuf, i64, i64),
}
/// Everything a restore is expected to reproduce, including the root folder.
fn snapshot(root: &Path) -> BTreeMap<PathBuf, Entry> {
    fn walk(root: &Path, path: &Path, out: &mut BTreeMap<PathBuf, Entry>) {
        let m = fs::symlink_metadata(path).unwrap();
        let (mode, mtime, nsec) = (m.mode() & 0o777, m.mtime(), m.mtime_nsec());
        let entry = if m.file_type().is_symlink() {
            Entry::Link(fs::read_link(path).unwrap(), mtime, nsec)
        } else if m.is_dir() {
            for child in fs::read_dir(path).unwrap() {
                walk(root, &child.unwrap().path(), out);
            }
            Entry::Dir(mode, mtime, nsec)
        } else {
            Entry::File(mode, mtime, nsec, fs::read(path).unwrap())
        };
        out.insert(path.strip_prefix(root).unwrap().to_path_buf(), entry);
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}
fn set_mode(path: &Path, mode: u32) {
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}
fn age(path: &Path, seconds: u64) {
    fs::File::open(path)
        .unwrap()
        .set_modified(SystemTime::UNIX_EPOCH + Duration::new(seconds, 123_456_789))
        .unwrap();
}
fn error_of<T: std::fmt::Debug>(result: std::io::Result<T>) -> String {
    result.unwrap_err().to_string()
}
fn roundtrip(f: &Fixture, source: &Path) -> PathBuf {
    let archive = f.path("archive");
    let restored = f.path("restored");
    create_archive(source, &archive, "p", "active").unwrap();
    verify_archive(&archive).unwrap();
    restore_archive(&archive, &restored).unwrap();
    restored
}

#[test]
fn restores_modes_times_empty_folders_links_and_hardlinked_files() {
    let f = Fixture::new("fidelity");
    let src = f.dir("src");
    let outside = f.path("outside");
    fs::write(&outside, b"not part of the project").unwrap();
    fs::create_dir_all(src.join("empty/nested")).unwrap();
    fs::create_dir_all(src.join("node_modules/.bin")).unwrap();
    fs::create_dir_all(src.join("readonly")).unwrap();
    fs::write(src.join("run.sh"), b"#!/bin/sh\n").unwrap();
    fs::write(src.join("secret"), b"private").unwrap();
    fs::write(src.join("readonly/file"), b"r").unwrap();
    fs::write(src.join("back\\slash"), b"legal on Linux").unwrap();
    fs::hard_link(src.join("run.sh"), src.join("hard")).unwrap();
    symlink("../../run.sh", src.join("node_modules/.bin/tool")).unwrap();
    symlink(&outside, src.join("absolute-link")).unwrap();
    symlink("missing", src.join("dangling")).unwrap();
    symlink("empty", src.join("folder-link")).unwrap();
    set_mode(&src.join("run.sh"), 0o755);
    set_mode(&src.join("secret"), 0o600);
    set_mode(&src.join("readonly/file"), 0o444);
    age(&src.join("run.sh"), 1_000_000);
    age(&src.join("empty/nested"), 2_000_000);
    age(&src.join("empty"), 3_000_000);
    set_mode(&src.join("readonly"), 0o555);
    set_mode(&src, 0o750);
    age(&src, 4_000_000);

    let before = snapshot(&src);
    let restored = roundtrip(&f, &src);
    assert_eq!(snapshot(&src), before, "backup changed the source");
    assert_eq!(snapshot(&restored), before);
    // Hardlinked names come back as two ordinary files.
    assert_eq!(fs::metadata(restored.join("hard")).unwrap().nlink(), 1);
    // The payload holds no links, so nothing in it can point elsewhere.
    assert!(!f.path("archive/payload/absolute-link").exists());
    assert_eq!(fs::read(&outside).unwrap(), b"not part of the project");
}

#[test]
fn restored_git_repository_is_clean_after_gc() {
    let f = Fixture::new("git");
    let src = f.dir("src");
    let git = |dir: &Path, args: &[&str]| {
        let output = Command::new("git")
            .arg("-C")
            .arg(dir)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
            .args(args)
            .output()
            .expect("git is required for this test");
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    };
    git(&src, &["init", "-q", "--template="]);
    fs::write(src.join("run.sh"), "#!/bin/sh\n").unwrap();
    set_mode(&src.join("run.sh"), 0o755);
    git(&src, &["add", "."]);
    git(&src, &["commit", "-qm", "first"]);
    // Leaves .git/refs holding only empty folders.
    git(&src, &["gc", "-q"]);
    let restored = roundtrip(&f, &src);
    assert_eq!(git(&restored, &["status", "--porcelain"]), "");
    git(&restored, &["fsck"]);
}

#[test]
fn errors_name_the_offending_path() {
    let f = Fixture::new("errors");
    let src = f.dir("src");
    let file = src.join("locked");
    fs::write(&file, b"x").unwrap();
    set_mode(&file, 0);
    if fs::read(&file).is_err() {
        let error = error_of(create_archive(&src, &f.path("a"), "p", "active"));
        assert!(error.contains("src/locked"), "{error}");
    }
    fs::remove_file(&file).unwrap();

    // APFS refuses such a name, so it cannot turn up on macOS.
    if cfg!(target_os = "linux") {
        let name = src.join(OsStr::from_bytes(b"bad-\xff-name"));
        fs::write(&name, b"x").unwrap();
        let error = error_of(create_archive(&src, &f.path("b"), "p", "active"));
        assert!(
            error.contains("not valid UTF-8") && error.contains("src/bad-"),
            "{error}"
        );
    }
    assert!(discover_interrupted_archives(&f.0).unwrap().is_empty());
}

#[test]
fn destination_is_checked_first_and_may_have_a_symlinked_parent() {
    let f = Fixture::new("destination");
    let src = f.dir("src");
    fs::create_dir(src.join("sub")).unwrap();
    fs::write(src.join("a"), b"x").unwrap();
    // A source that cannot be archived shows the destination was checked first.
    assert!(Command::new("mkfifo")
        .arg(src.join("s"))
        .status()
        .unwrap()
        .success());
    let real = f.dir("real");
    symlink(&real, f.path("alias")).unwrap();

    let error = error_of(create_archive(&src, &real, "p", "active"));
    assert!(error.contains("destination already exists"), "{error}");
    let error = error_of(create_archive(&src, &f.path("no/bk"), "p", "active"));
    assert!(error.contains("parent folder does not exist"), "{error}");

    symlink(src.join("sub"), f.path("into-source")).unwrap();
    for inside in [src.join("bk"), f.path("into-source/bk")] {
        let error = error_of(create_archive(&src, &inside, "p", "active"));
        assert!(error.contains("inside the folder being read"), "{error}");
    }
    assert_eq!(fs::read_dir(src.join("sub")).unwrap().count(), 0);
    fs::remove_file(src.join("s")).unwrap();

    let receipt = create_archive(&src, &f.path("alias/bk"), "p", "active").unwrap();
    assert_eq!(Path::new(&receipt.destination), real.join("bk"));
    let error = error_of(restore_archive(&real.join("bk"), &real.join("bk/inner")));
    assert!(error.contains("inside the folder being read"), "{error}");
    restore_archive(&f.path("alias/bk"), &f.path("alias/out")).unwrap();
    assert_eq!(fs::read(real.join("out/a")).unwrap(), b"x");
}

/// HOME is set only for a child copy of this test, never for this process.
#[test]
fn tilde_destination_is_inside_home() {
    if std::env::var_os("KAZORBIT_TILDE_CHILD").is_some() {
        let source = PathBuf::from("~/project");
        create_archive(&source, Path::new("~/backup"), "p", "active").unwrap();
        restore_archive(Path::new("~/backup"), Path::new("~/restored")).unwrap();
        return;
    }
    let f = Fixture::new("tilde");
    fs::write(f.dir("project").join("a"), b"x").unwrap();
    let status = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "tilde_destination_is_inside_home"])
        .env("HOME", &f.0)
        .env("KAZORBIT_TILDE_CHILD", "1")
        .status()
        .unwrap();
    assert!(status.success());
    assert_eq!(fs::read(f.path("restored/a")).unwrap(), b"x");
}

fn hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
/// Writes an archive by hand, as an attacker could.
fn forge(f: &Fixture, payload: &[(&str, &[u8])], manifest: &Value) -> PathBuf {
    let archive = f.path("archive");
    remove(&archive);
    fs::create_dir_all(archive.join("payload")).unwrap();
    for (path, content) in payload {
        let path = archive.join("payload").join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }
    fs::write(
        archive.join("kazorbit-archive.json"),
        serde_json::to_vec(manifest).unwrap(),
    )
    .unwrap();
    archive
}

#[test]
fn hostile_manifests_are_rejected_without_writing_outside() {
    let f = Fixture::new("hostile");
    let victim = f.dir("victim");
    let meta = json!({"mode": 0o644, "mtime": 0, "mtime_nsec": 0});
    let dir_meta = json!({"mode": 0o755, "mtime": 0, "mtime_nsec": 0});
    let file = |path: &str| json!({"path": path, "size": 1, "sha256": hex(b"x"), "metadata": meta});
    let dir = |path: &str| json!({"path": path, "metadata": dir_meta});
    let link = |path: &str| json!({"path": path, "target": victim, "mtime": 0, "mtime_nsec": 0});
    let manifest = |files: Vec<Value>, directories: Vec<Value>, symlinks: Vec<Value>| {
        let total = files.len();
        json!({
            "format": "kazorbit-project-archive", "version": 2,
            "project_id": "p", "lifecycle": "active", "root": dir_meta,
            "files": files, "directories": directories, "symlinks": symlinks,
            "total_bytes": total
        })
    };
    let mut set_id = file("a");
    set_id["metadata"]["mode"] = json!(0o4755);
    let cases = [
        (
            "parent traversal",
            manifest(vec![file("../escape")], vec![], vec![]),
        ),
        (
            "absolute path",
            manifest(vec![file("/escape")], vec![], vec![]),
        ),
        (
            "folder traversal",
            manifest(vec![], vec![dir("..")], vec![]),
        ),
        (
            "link traversal",
            manifest(vec![], vec![], vec![link("../escape")]),
        ),
        (
            "file under a link",
            manifest(vec![file("l/a")], vec![], vec![link("l")]),
        ),
        (
            "link under a link",
            manifest(vec![], vec![], vec![link("l"), link("l/b")]),
        ),
        (
            "link and folder of one name",
            manifest(vec![file("l/a")], vec![dir("l")], vec![link("l")]),
        ),
        (
            "unlisted parent",
            manifest(vec![file("d/a")], vec![], vec![]),
        ),
        ("set-id mode", manifest(vec![set_id], vec![], vec![])),
        (
            "another version",
            json!({
                "format": "kazorbit-project-archive", "version": 1,
                "project_id": "p", "lifecycle": "active", "root": dir_meta,
                "files": [], "total_bytes": 0
            }),
        ),
    ];
    for (name, manifest) in cases {
        let archive = forge(&f, &[("a", b"x")], &manifest);
        assert!(verify_archive(&archive).is_err(), "{name} verified");
        assert!(
            restore_archive(&archive, &f.path("out")).is_err(),
            "{name} restored"
        );
        assert!(!f.path("out").exists(), "{name} created a destination");
        assert!(!f.path("escape").exists(), "{name} escaped");
        assert_eq!(fs::read_dir(&victim).unwrap().count(), 0, "{name}");
    }
}

#[test]
fn altered_payload_is_rejected() {
    let f = Fixture::new("tamper");
    let src = f.dir("src");
    fs::create_dir(src.join("empty")).unwrap();
    fs::write(src.join("a"), b"x").unwrap();
    let archive = f.path("archive");
    create_archive(&src, &archive, "p", "active").unwrap();
    let rejected = |what: &str| {
        assert!(verify_archive(&archive).is_err(), "{what}");
        assert!(restore_archive(&archive, &f.path("out")).is_err(), "{what}");
        assert!(!f.path("out").exists(), "{what}");
    };
    let payload = archive.join("payload");
    fs::write(payload.join("a"), b"y").unwrap();
    rejected("changed content");
    fs::write(payload.join("a"), b"x").unwrap();
    symlink("/etc/passwd", payload.join("link")).unwrap();
    rejected("added link");
    fs::remove_file(payload.join("link")).unwrap();
    fs::remove_dir(payload.join("empty")).unwrap();
    rejected("removed folder");
}

/// The former 16 MiB manifest limit failed here, after copying everything.
/// Slow on a real disk because every file is synced:
/// `cargo test --test archive -- --ignored`
#[test]
#[ignore]
fn many_files_with_long_paths() {
    let f = Fixture::new("many");
    let deep = f.dir("src/node_modules/@some-scope/a-fairly-long-package-name/dist/esm/utils");
    for i in 0..120_000 {
        fs::write(
            deep.join(format!("module-file-number-{i:06}.d.ts.map")),
            b"",
        )
        .unwrap();
    }
    let receipt = create_archive(&f.path("src"), &f.path("archive"), "p", "active").unwrap();
    assert_eq!(receipt.file_count, 120_000);
    restore_archive(&f.path("archive"), &f.path("out")).unwrap();
}

#[test]
fn a_backup_leaves_the_quarantine_out() {
    let f = Fixture::new("quarantine");
    let src = f.dir("src");
    fs::write(src.join("kept"), b"x").unwrap();
    fs::create_dir_all(src.join(".kazorbit-trash/batch")).unwrap();
    fs::write(src.join(".kazorbit-trash/batch/old"), b"y").unwrap();

    let restored = roundtrip(&f, &src);
    assert!(restored.join("kept").exists());
    assert!(!restored.join(".kazorbit-trash").exists());
    assert!(!f.path("archive/payload/.kazorbit-trash").exists());
}

#[test]
fn a_backup_works_below_a_folder_that_can_be_entered_but_not_listed() {
    let fixture = Fixture::new("unlisted-parent");
    let home = fixture.dir("homes/ada");
    fs::create_dir(home.join("app")).unwrap();
    fs::write(home.join("app/file"), "x").unwrap();
    let homes = fixture.path("homes");
    fs::set_permissions(&homes, fs::Permissions::from_mode(0o311)).unwrap();

    let made = create_archive(&home.join("app"), &home.join("copy"), "p", "active");
    let listed = discover_interrupted_archives(&home);

    fs::set_permissions(&homes, fs::Permissions::from_mode(0o755)).unwrap();
    // macOS has no way to open such a folder.
    if cfg!(target_os = "linux") {
        assert!(made.unwrap().verified);
        assert!(listed.unwrap().is_empty());
    }
}

#[test]
fn a_folder_nested_without_end_is_refused_rather_than_followed() {
    let fixture = Fixture::new("deep");
    let source = fixture.dir("source");
    fs::create_dir_all(source.join("d/".repeat(300))).unwrap();
    let error = create_archive(&source, &fixture.path("copy"), "p", "active").unwrap_err();
    assert!(error.to_string().contains("nested too deeply"), "{error}");
}
