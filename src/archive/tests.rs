use super::operations::create_bounded;
use super::*;
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};
static N: AtomicUsize = AtomicUsize::new(0);
fn temp() -> PathBuf {
    let p = std::env::temp_dir().join(format!(
        "kazorbit-archive-test-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&p).unwrap();
    // The temporary folder is a link on macOS.
    fs::canonicalize(&p).unwrap()
}
#[test]
fn operation_handles_reject_duplicates_clear_stale_handles_and_isolate_cancellation() {
    use std::sync::{Arc, Barrier};

    let registry = ArchiveOperationRegistry::default();
    assert!(registry.register("").is_err());
    let first = registry.register("first").unwrap();
    let second = registry.register("second").unwrap();
    assert_eq!(
        registry.register("first").unwrap_err().kind(),
        std::io::ErrorKind::AlreadyExists
    );
    assert!(!registry.cancel("stale").unwrap());

    let barrier = Arc::new(Barrier::new(3));
    let first_registry = registry.clone();
    let first_barrier = Arc::clone(&barrier);
    let first_cancel = std::thread::spawn(move || {
        first_barrier.wait();
        first_registry.cancel("first").unwrap()
    });
    let second_registry = registry.clone();
    let second_barrier = Arc::clone(&barrier);
    let second_cancel = std::thread::spawn(move || {
        second_barrier.wait();
        second_registry.cancel("second").unwrap()
    });
    barrier.wait();
    assert!(first_cancel.join().unwrap());
    assert!(second_cancel.join().unwrap());
    assert_eq!(
        first.check().unwrap_err().kind(),
        std::io::ErrorKind::Interrupted
    );
    assert_eq!(
        second.check().unwrap_err().kind(),
        std::io::ErrorKind::Interrupted
    );

    registry.unregister("first");
    assert!(!registry.cancel("first").unwrap());
    assert!(registry.register("first").is_ok());
}

#[test]
fn destination_parent_swap_after_validation_fails_closed() {
    let r = temp();
    let src = r.join("src");
    let parent = r.join("destination-parent");
    let displaced = r.join("destination-parent-displaced");
    fs::create_dir(&src).unwrap();
    fs::create_dir(&parent).unwrap();
    fs::write(src.join("a"), b"x").unwrap();
    let parent_for_hook = parent.clone();
    let displaced_for_hook = displaced.clone();
    let mut swapped = false;
    ARCHIVE_TEST_HOOK.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(move |point| {
            if point != "after-target-validation" {
                return;
            }
            assert!(!swapped, "test seam invoked more than once");
            fs::rename(&parent_for_hook, &displaced_for_hook).unwrap();
            fs::create_dir(&parent_for_hook).unwrap();
            swapped = true;
        }));
    });
    let result = create_archive(&src, &parent.join("backup"), "p", "active");
    ARCHIVE_TEST_HOOK.with(|hook| *hook.borrow_mut() = None);
    assert!(result.is_err(), "parent swap must fail closed");
    assert!(!parent.join("backup").exists());
    assert!(!displaced.join("backup").exists());
    fs::remove_dir_all(r).unwrap();
}

#[test]
fn source_swaps_at_open_and_copy_boundaries_fail_closed_without_losing_originals() {
    for hook_point in ["after-source-open", "before-copy"] {
        let r = temp();
        let src = r.join("src");
        let displaced = r.join("src-displaced");
        fs::create_dir(&src).unwrap();
        fs::write(src.join("original"), b"keep me").unwrap();
        let src_for_hook = src.clone();
        let displaced_for_hook = displaced.clone();
        let expected_point = hook_point;
        let mut swapped = false;
        ARCHIVE_TEST_HOOK.with(|hook| {
            *hook.borrow_mut() = Some(Box::new(move |point| {
                if point != expected_point {
                    return;
                }
                assert!(!swapped, "test seam invoked more than once");
                fs::rename(&src_for_hook, &displaced_for_hook).unwrap();
                fs::create_dir(&src_for_hook).unwrap();
                swapped = true;
            }));
        });
        let result = create_archive(&src, &r.join("archive"), "p", "active");
        ARCHIVE_TEST_HOOK.with(|hook| *hook.borrow_mut() = None);
        assert!(result.is_err(), "{hook_point} source swap must fail closed");
        assert_eq!(fs::read(displaced.join("original")).unwrap(), b"keep me");
        assert!(!r.join("archive").exists());
        fs::remove_dir_all(r).unwrap();
    }
}

#[test]
fn archive_swap_after_open_fails_restore_without_creating_destination() {
    let r = temp();
    let src = r.join("src");
    let archive = r.join("archive");
    let displaced = r.join("archive-displaced");
    fs::create_dir(&src).unwrap();
    fs::write(src.join("original"), b"keep me").unwrap();
    create_archive(&src, &archive, "p", "active").unwrap();
    let archive_for_hook = archive.clone();
    let displaced_for_hook = displaced.clone();
    let mut swapped = false;
    ARCHIVE_TEST_HOOK.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(move |point| {
            if point != "after-archive-open" {
                return;
            }
            assert!(!swapped, "test seam invoked more than once");
            fs::rename(&archive_for_hook, &displaced_for_hook).unwrap();
            fs::create_dir(&archive_for_hook).unwrap();
            swapped = true;
        }));
    });
    let result = restore_archive(&archive, &r.join("restored"));
    ARCHIVE_TEST_HOOK.with(|hook| *hook.borrow_mut() = None);
    assert!(result.is_err(), "archive swap must fail closed");
    assert!(!r.join("restored").exists());
    assert!(displaced.join(MANIFEST).exists());
    assert_eq!(fs::read(src.join("original")).unwrap(), b"keep me");
    fs::remove_dir_all(r).unwrap();
}

#[test]
fn destination_parent_swap_before_promotion_fails_without_promoting_stage() {
    let r = temp();
    let src = r.join("src");
    let parent = r.join("destination-parent");
    let displaced = r.join("destination-parent-displaced");
    fs::create_dir(&src).unwrap();
    fs::create_dir(&parent).unwrap();
    fs::write(src.join("original"), b"keep me").unwrap();
    let parent_for_hook = parent.clone();
    let displaced_for_hook = displaced.clone();
    let mut swapped = false;
    ARCHIVE_TEST_HOOK.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(move |point| {
            if point != "before-promotion" {
                return;
            }
            assert!(!swapped, "test seam invoked more than once");
            fs::rename(&parent_for_hook, &displaced_for_hook).unwrap();
            fs::create_dir(&parent_for_hook).unwrap();
            swapped = true;
        }));
    });
    let result = create_archive(&src, &parent.join("backup"), "p", "active");
    ARCHIVE_TEST_HOOK.with(|hook| *hook.borrow_mut() = None);
    assert!(result.is_err(), "promotion parent swap must fail closed");
    assert!(!parent.join("backup").exists());
    assert!(!displaced.join("backup").exists());
    assert_eq!(fs::read(src.join("original")).unwrap(), b"keep me");
    fs::remove_dir_all(r).unwrap();
}

#[test]
fn roundtrip_includes_dirty_and_untracked_regular_files() {
    let r = temp();
    let src = r.join("src");
    fs::create_dir(&src).unwrap();
    fs::write(src.join("a"), b"x").unwrap();
    fs::create_dir(src.join("nested")).unwrap();
    fs::write(src.join("nested/b"), b"y").unwrap();
    fs::write(src.join("dirty-but-uncommitted"), b"dirty").unwrap();
    fs::write(src.join("untracked.txt"), b"untracked").unwrap();
    let arc = r.join("backup");
    assert!(create_archive(&src, &arc, "p1", "paused").unwrap().verified);
    assert!(create_archive(&src, &arc, "p1", "paused").is_err());
    let dst = r.join("restored");
    restore_archive(&arc, &dst).unwrap();
    assert_eq!(fs::read(dst.join("nested/b")).unwrap(), b"y");
    assert_eq!(
        fs::read(dst.join("dirty-but-uncommitted")).unwrap(),
        b"dirty"
    );
    assert_eq!(fs::read(dst.join("untracked.txt")).unwrap(), b"untracked");
    assert_eq!(fs::read(src.join("a")).unwrap(), b"x");
    fs::remove_dir_all(r).unwrap();
}
fn make_fifo(path: &Path) {
    let fifo = CString::new(path.as_os_str().as_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
}
#[test]
fn refuses_special_files_and_names_them() {
    let r = temp();
    let src = r.join("src");
    fs::create_dir(&src).unwrap();
    make_fifo(&src.join("fifo"));
    let error = create_archive(&src, &r.join("c"), "p", "active").unwrap_err();
    assert!(error.to_string().contains("src/fifo"), "{error}");
    assert!(!r.join("c").exists());
    fs::remove_dir_all(r).unwrap();
}
#[test]
fn failed_archive_preserves_originals_existing_foreign_destination_and_no_partial_stage() {
    let r = temp();
    let src = r.join("src");
    let parent = r.join("parent");
    let foreign = parent.join("foreign");
    fs::create_dir(&src).unwrap();
    fs::create_dir(&parent).unwrap();
    fs::create_dir(&foreign).unwrap();
    fs::write(src.join("original"), b"keep me").unwrap();
    fs::write(foreign.join("sentinel"), b"do not touch").unwrap();
    make_fifo(&src.join("refused-fifo"));
    assert!(create_archive(&src, &parent.join("backup"), "p", "active").is_err());
    assert_eq!(fs::read(src.join("original")).unwrap(), b"keep me");
    assert!(src.join("refused-fifo").exists());
    assert_eq!(fs::read(foreign.join("sentinel")).unwrap(), b"do not touch");
    assert!(!parent.join("backup").exists());
    assert!(discover_interrupted_archives(&parent).unwrap().is_empty());
    fs::remove_dir_all(r).unwrap();
}

#[test]
fn a_cancelled_backup_leaves_nothing() {
    let r = temp();
    let src = r.join("src");
    fs::create_dir(&src).unwrap();
    fs::write(src.join("a"), b"x").unwrap();
    let c = ArchiveCancellation::new();
    c.cancel();
    assert_eq!(
        create_archive_with_cancel(&src, &r.join("arc"), "p", "active", &c)
            .unwrap_err()
            .kind(),
        std::io::ErrorKind::Interrupted
    );
    assert!(!r.join("arc").exists());
    assert!(discover_interrupted_archives(&r).unwrap().is_empty());
    fs::remove_dir_all(r).unwrap();
}
#[test]
fn source_folder_removed_during_backup_is_not_recreated() {
    let r = temp();
    let src = r.join("src");
    fs::create_dir_all(src.join("build/out")).unwrap();
    fs::write(src.join("build/out/a"), b"x").unwrap();
    let build = src.join("build");
    ARCHIVE_TEST_HOOK.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(move |point| {
            if point == "before-copy" {
                fs::remove_dir_all(&build).unwrap();
            }
        }));
    });
    let result = create_archive(&src, &r.join("arc"), "p", "active");
    ARCHIVE_TEST_HOOK.with(|hook| *hook.borrow_mut() = None);
    let error = result.unwrap_err().to_string();
    assert!(error.contains("src/build/out/a"), "{error}");
    assert!(error.contains("unfinished copy was left at"), "{error}");
    assert!(!src.join("build").exists(), "backup wrote into the source");
    assert!(!r.join("arc").exists());
    fs::remove_dir_all(r).unwrap();
}

#[test]
fn limits_are_checked_before_anything_is_written() {
    let r = temp();
    let src = r.join("src");
    fs::create_dir_all(src.join("d")).unwrap();
    fs::write(src.join("d/a"), b"12345").unwrap();
    let small = [
        Limits {
            entries: 1,
            ..LIMITS
        },
        Limits { bytes: 4, ..LIMITS },
        Limits {
            manifest: 10,
            ..LIMITS
        },
    ];
    for limits in small {
        let cancel = ArchiveCancellation::new();
        assert!(create_bounded(&src, &r.join("arc"), "p", "active", &cancel, limits).is_err());
        assert_eq!(fs::read_dir(&r).unwrap().count(), 1, "a stage was created");
    }
    fs::remove_dir_all(r).unwrap();
}

#[test]
fn leading_tilde_is_the_home_directory() {
    let home = Some(OsStr::new("/home/someone"));
    let expand = |path: &str| expand_home(Path::new(path), home).unwrap();
    assert_eq!(expand("~"), Path::new("/home/someone"));
    assert_eq!(expand("~/bk"), Path::new("/home/someone/bk"));
    assert_eq!(expand("/a/~"), Path::new("/a/~"));
    assert_eq!(expand("./~"), Path::new("./~"));
    assert!(expand_home(Path::new("~/bk"), None).is_err());
}

#[test]
fn malformed_manifest_rejects_ancestor_collision_and_tamper() {
    let r = temp();
    let src = r.join("src");
    fs::create_dir(&src).unwrap();
    fs::write(src.join("a"), b"x").unwrap();
    let arc = r.join("arc");
    create_archive(&src, &arc, "p", "active").unwrap();
    let meta = r#""metadata":{"mode":420,"mtime":0,"mtime_nsec":0}"#;
    let zero = "0".repeat(64);
    let file = |path: &str| format!(r#"{{"path":"{path}","size":1,"sha256":"{zero}",{meta}}}"#);
    let manifest = format!(
        r#"{{"format":"{FORMAT}","version":{VERSION},"project_id":"p","lifecycle":"active","root":{{"mode":493,"mtime":0,"mtime_nsec":0}},"files":[{},{}],"total_bytes":2}}"#,
        file("a"),
        file("a/b"),
    );
    fs::write(arc.join(MANIFEST), manifest).unwrap();
    assert!(verify_archive(&arc).is_err());
    fs::remove_dir_all(r).unwrap();
}

#[test]
fn only_an_unfinished_copy_is_deleted_and_nothing_outside_it() {
    let base = std::env::temp_dir().join(crate::unique_id("discard"));
    let stage = base.join(format!("{STAGE_PREFIX}1-2-0"));
    std::fs::create_dir_all(stage.join("payload/locked")).unwrap();
    std::fs::write(stage.join("payload/locked/file"), "x").unwrap();
    std::fs::create_dir_all(base.join("keep")).unwrap();
    std::fs::write(base.join("keep/file"), "x").unwrap();
    std::os::unix::fs::symlink(base.join("keep"), stage.join("payload/link")).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(
        stage.join("payload/locked"),
        std::fs::Permissions::from_mode(0o500),
    )
    .unwrap();

    assert!(discard_interrupted_archive(&base, "keep").is_err());
    let name = stage.file_name().unwrap().to_str().unwrap();
    discard_interrupted_archive(&base, name).unwrap();
    assert!(!stage.exists());
    assert!(base.join("keep/file").exists());
    std::fs::remove_dir_all(base).unwrap();
}
