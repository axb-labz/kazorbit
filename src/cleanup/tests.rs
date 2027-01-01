use super::*;
use std::os::unix::fs::symlink;
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

struct Fixture(PathBuf);

impl Fixture {
    fn new(name: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let root = std::env::temp_dir().join(format!(
            "kazorbit-cleanup-{name}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        Self(fs::canonicalize(root).unwrap())
    }

    fn write(&self, path: &str, content: &str) -> PathBuf {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, content).unwrap();
        path
    }

    fn mkdir(&self, path: &str) -> PathBuf {
        let path = self.0.join(path);
        fs::create_dir_all(&path).unwrap();
        path
    }

    /// A Node project with an installed dependency.
    fn node(name: &str) -> Self {
        let fixture = Self::new(name);
        fixture.write("package.json", "{}");
        fixture.write("node_modules/dep/index.js", "module.exports = 1\n");
        fixture
    }

    fn git(&self, arguments: &[&str]) -> String {
        let output = Command::new("git")
            .current_dir(&self.0)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .args(["-c", "user.name=fixture"])
            .args(["-c", "user.email=fixture@example.invalid"])
            .args(arguments)
            .output()
            .unwrap();
        assert!(output.status.success(), "git {arguments:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn eligible(plan: &CleanupPlan) -> Vec<&str> {
    plan.items
        .iter()
        .map(|item| item.relative_path.as_str())
        .collect()
}

fn reason<'a>(plan: &'a CleanupPlan, relative: &str) -> &'a str {
    &plan
        .uncertain
        .iter()
        .find(|item| item.relative_path == relative)
        .unwrap_or_else(|| panic!("{relative} is not uncertain: {plan:?}"))
        .reason
}

#[test]
fn a_non_empty_dependency_folder_with_symlinks_is_eligible_and_sized() {
    let fixture = Fixture::node("eligible");
    fixture.write("node_modules/dep/big.bin", &"x".repeat(64 * 1024));
    fixture.mkdir("node_modules/.bin");
    let outside = Fixture::new("eligible-outside");
    outside.write("huge", &"y".repeat(1024 * 1024));
    symlink("../dep/index.js", fixture.0.join("node_modules/.bin/dep")).unwrap();
    symlink(&outside.0, fixture.0.join("node_modules/linked")).unwrap();
    fixture.write(".env", "SECRET=do-not-read");
    fixture.write("catalog.sqlite", "catalog");

    let plan = preview_cleanup(&fixture.0).unwrap();

    assert_eq!(eligible(&plan), ["node_modules"]);
    let bytes = plan.items[0].estimated_bytes;
    assert!((64 * 1024..512 * 1024).contains(&bytes), "{bytes}");
    assert!(plan.items[0].regeneration_note.contains("install"));
    assert!(plan.protected.iter().any(|i| i.relative_path == ".env"));
    assert!(plan
        .protected
        .iter()
        .any(|i| i.relative_path == "catalog.sqlite"));
    assert!(!format!("{plan:?}").contains("do-not-read"));
}

#[test]
fn large_files_do_not_fail_the_preview() {
    let fixture = Fixture::node("large");
    for path in ["dataset.bin", "node_modules/dep/model.bin"] {
        File::create(fixture.0.join(path))
            .unwrap()
            .set_len(130 * 1024 * 1024)
            .unwrap();
    }
    let plan = preview_cleanup(&fixture.0).unwrap();
    assert_eq!(eligible(&plan), ["node_modules"]);
}

#[test]
fn an_artifact_without_its_manifest_is_never_eligible() {
    let fixture = Fixture::new("no-manifest");
    fixture.write("target/user-notes.txt", "keep");
    fixture.write("node_modules/x", "keep");

    let plan = preview_cleanup(&fixture.0).unwrap();

    assert!(plan.items.is_empty());
    assert!(reason(&plan, "target").contains("manifest"));
    let receipt = execute_cleanup_plan(&plan, true, false).unwrap();
    assert_eq!(receipt.state, "blocked");
    assert!(fixture.0.join("target/user-notes.txt").exists());
    assert!(!fixture.0.join(TRASH).exists());
}

#[test]
fn nested_apps_are_found_but_source_folders_with_common_names_are_ignored() {
    let fixture = Fixture::new("monorepo");
    fixture.write("apps/web/package.json", "{}");
    fixture.write("apps/web/node_modules/a/b.js", "1");
    fixture.write("scripts/build/release.sh", "echo");

    let plan = preview_cleanup(&fixture.0).unwrap();

    assert_eq!(eligible(&plan), ["apps/web/node_modules"]);
    assert!(plan.uncertain.is_empty(), "{:?}", plan.uncertain);
}

#[test]
fn git_tracking_and_ignore_rules_decide_eligibility() {
    let fixture = Fixture::new("git");
    fixture.write("package.json", "{}");
    fixture.write(".gitignore", "dist/\nnode_modules/\n");
    fixture.write("build/handwritten.js", "source");
    fixture.write("coverage/report.txt", "not ignored");
    fixture.write("dist/app.js", "generated");
    fixture.write("node_modules/dep/index.js", "1");
    fixture.git(&["init", "-q"]);
    fixture.git(&["add", "build"]);

    let plan = preview_cleanup(&fixture.0).unwrap();

    assert_eq!(eligible(&plan), ["dist", "node_modules"]);
    assert!(reason(&plan, "build").contains("tracked"));
    assert!(reason(&plan, "coverage").contains("ignore"));

    fixture.git(&["add", "-f", "node_modules"]);
    let plan = preview_cleanup(&fixture.0).unwrap();
    assert!(reason(&plan, "node_modules").contains("tracked"));
}

#[test]
fn build_output_holding_data_or_without_git_is_kept() {
    let fixture = Fixture::new("data");
    fixture.write("package.json", "{}");
    fixture.write("dist/app.js", "generated");
    let plan = preview_cleanup(&fixture.0).unwrap();
    assert!(reason(&plan, "dist").contains("no Git repository"));

    fixture.write(".gitignore", "dist/\n");
    fixture.git(&["init", "-q"]);
    fixture.write("dist/local.sqlite", "rows");
    let plan = preview_cleanup(&fixture.0).unwrap();
    assert!(reason(&plan, "dist").contains("local.sqlite"));
}

#[test]
fn passive_preview_never_offers_or_authorizes_anything() {
    let fixture = Fixture::node("passive");
    let plan = preview_cleanup_passive(&fixture.0).unwrap();
    assert!(plan.items.is_empty());
    assert!(reason(&plan, "node_modules").contains("passive"));

    let mut forged = plan.clone();
    forged.items = forged.uncertain.clone();
    assert!(execute_cleanup_plan(&forged, true, false).is_err());
    assert!(fixture.0.join("node_modules").exists());
}

#[test]
fn forged_items_and_timestamps_are_rejected() {
    let fixture = Fixture::node("forged");
    fixture.write("target/user-sentinel.txt", "do not move");
    let plan = preview_cleanup(&fixture.0).unwrap();

    let mut forged = plan.clone();
    forged.items = forged.uncertain.clone();
    let error = execute_cleanup_plan(&forged, true, false).unwrap_err();
    assert!(error.to_string().contains("stale"), "{error}");

    let mut forged = plan.clone();
    forged.expires_at = i64::MAX;
    let error = execute_cleanup_plan(&forged, true, false).unwrap_err();
    assert!(error.to_string().contains("preview"), "{error}");

    let mut forged = plan.clone();
    forged.items[0].path = "/etc".into();
    assert!(execute_cleanup_plan(&forged, true, false).is_err());

    let mut forged = plan.clone();
    forged.expires_at = 0;
    let error = execute_cleanup_plan(&forged, true, false).unwrap_err();
    assert!(error.to_string().contains("expired"), "{error}");

    assert!(fixture.0.join("target/user-sentinel.txt").exists());
    assert!(fixture.0.join("node_modules").exists());
    assert!(!fixture.0.join(TRASH).exists());
}

#[test]
fn a_change_after_preview_makes_the_plan_stale() {
    let fixture = Fixture::node("stale");
    let plan = preview_cleanup(&fixture.0).unwrap();
    let file = fixture.write("node_modules/dep/index.js", "module.exports = 2\n");
    File::options()
        .write(true)
        .open(file)
        .unwrap()
        .set_modified(std::time::UNIX_EPOCH)
        .unwrap();

    let error = execute_cleanup_plan(&plan, true, false).unwrap_err();

    assert!(error.to_string().contains("stale"), "{error}");
    assert!(fixture.0.join("node_modules").exists());
}

#[test]
fn cancellation_and_running_services_leave_everything_alone() {
    let fixture = Fixture::node("guards");
    let plan = preview_cleanup(&fixture.0).unwrap();

    let canceled = execute_cleanup_plan(&plan, false, false).unwrap();
    assert_eq!(canceled.state, "canceled");

    let active = execute_cleanup_plan(&plan, true, true).unwrap();
    assert_eq!(active.state, "blocked");
    assert!(active.message.contains("active service"));
    assert!(fixture.0.join("node_modules").exists());
}

#[test]
fn a_subset_of_the_plan_can_be_cleaned_then_restored_and_purged() {
    let fixture = Fixture::new("round-trip");
    fixture.write("package.json", "{}");
    fixture.write(".gitignore", "dist/\nnode_modules/\n");
    fixture.write("dist/app.js", &"a".repeat(8192));
    fixture.write("node_modules/dep/index.js", &"b".repeat(8192));
    fixture.git(&["init", "-q"]);

    let mut plan = preview_cleanup(&fixture.0).unwrap();
    plan.items
        .retain(|item| item.relative_path == "node_modules");
    let receipt = execute_cleanup_plan(&plan, true, false).unwrap();

    assert_eq!(receipt.state, "completed", "{receipt:?}");
    assert_eq!(receipt.reclaimed_bytes, 0);
    assert!(receipt.quarantined_bytes >= 8192);
    assert!(!fixture.0.join("node_modules").exists());
    assert!(fixture.0.join("dist/app.js").exists());
    assert!(!fixture.git(&["status", "--porcelain"]).contains("trash"));

    let entries = list_quarantine(&fixture.0).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].relative_path, "node_modules");

    fixture.mkdir("node_modules");
    let error = restore_quarantined(&fixture.0, &entries[0].id).unwrap_err();
    assert!(error.to_string().contains("exists"), "{error}");
    fs::remove_dir(fixture.0.join("node_modules")).unwrap();
    restore_quarantined(&fixture.0, &entries[0].id).unwrap();
    assert!(fixture.0.join("node_modules/dep/index.js").exists());
    assert!(list_quarantine(&fixture.0).unwrap().is_empty());

    let plan = preview_cleanup(&fixture.0).unwrap();
    assert_eq!(
        execute_cleanup_plan(&plan, true, false).unwrap().state,
        "completed"
    );
    assert!(purge_quarantine(&fixture.0).unwrap() >= 16 * 1024);
    assert!(!fixture.0.join(TRASH).exists());
    assert_eq!(purge_quarantine(&fixture.0).unwrap(), 0);
}

#[test]
fn a_hostile_quarantine_cannot_reach_outside_itself() {
    let fixture = Fixture::new("hostile");
    let outside = Fixture::new("hostile-outside");
    outside.write("node_modules/sentinel", "outside");

    // A symlinked quarantine is never followed.
    symlink(&outside.0, fixture.0.join(TRASH)).unwrap();
    assert!(list_quarantine(&fixture.0).is_err());
    assert!(purge_quarantine(&fixture.0).is_err());
    fs::remove_file(fixture.0.join(TRASH)).unwrap();

    // Manifest entries that point elsewhere are ignored.
    fixture.write(".kazorbit-trash/batch/000-node_modules/x", "1");
    fixture.write(
        ".kazorbit-trash/batch/manifest.json",
        r#"[{"slot":"000-node_modules","relative_path":"../escape/node_modules","bytes":1,"created_at":1},
            {"slot":"..","relative_path":"node_modules","bytes":1,"created_at":1},
            {"slot":"000-node_modules","relative_path":"src","bytes":1,"created_at":1}]"#,
    );
    assert!(list_quarantine(&fixture.0).unwrap().is_empty());
    assert_eq!(purge_quarantine(&fixture.0).unwrap(), 0);
    assert!(fixture.0.join(".kazorbit-trash/batch").exists());
    assert!(outside.0.join("node_modules/sentinel").exists());
}

#[test]
fn purge_refuses_a_quarantine_that_git_tracks() {
    let fixture = Fixture::new("tracked-trash");
    fixture.write(".kazorbit-trash/batch/000-dist/shipped.txt", "keep");
    fixture.write(
        ".kazorbit-trash/batch/manifest.json",
        r#"[{"slot":"000-dist","relative_path":"dist","bytes":1,"created_at":1}]"#,
    );
    fixture.git(&["init", "-q"]);
    fixture.git(&["add", "-f", TRASH]);

    let error = purge_quarantine(&fixture.0).unwrap_err();

    assert!(error.to_string().contains("tracked"), "{error}");
    assert!(fixture
        .0
        .join(".kazorbit-trash/batch/000-dist/shipped.txt")
        .exists());
}

#[test]
fn an_unusable_quarantine_reports_failures_without_moving_anything() {
    let fixture = Fixture::node("unusable");
    fixture.write(TRASH, "not a directory");
    let plan = preview_cleanup(&fixture.0).unwrap();

    let receipt = execute_cleanup_plan(&plan, true, false).unwrap();

    assert_eq!(receipt.state, "failed");
    assert_eq!(receipt.quarantined_bytes, 0);
    assert!(receipt.items.iter().all(|item| item.status == "failed"));
    assert!(fixture.0.join("node_modules").exists());
}

#[test]
fn an_existing_batch_is_never_reused() {
    let fixture = Fixture::node("collision");
    let plan = preview_cleanup(&fixture.0).unwrap();
    fixture.mkdir(&format!(
        "{TRASH}/{}-{}",
        plan.created_at,
        &plan.fingerprint[..16]
    ));

    let receipt = execute_cleanup_plan(&plan, true, false).unwrap();

    assert_eq!(receipt.state, "failed");
    assert!(fixture.0.join("node_modules").exists());
}

#[test]
fn swapping_the_quarantine_during_the_move_stays_contained() {
    let fixture = Fixture::node("trash-race");
    let outside = Fixture::new("trash-race-outside");
    let plan = preview_cleanup(&fixture.0).unwrap();

    let receipt = execute(&plan, true, false, || {
        fs::rename(fixture.0.join(TRASH), fixture.0.join("moved-trash")).unwrap();
        symlink(&outside.0, fixture.0.join(TRASH)).unwrap();
    })
    .unwrap();

    assert_eq!(receipt.state, "completed");
    assert_eq!(fs::read_dir(&outside.0).unwrap().count(), 0);
    assert!(fixture.0.join("moved-trash").exists());
}

#[test]
fn swapping_the_source_after_the_final_check_is_rolled_back() {
    let fixture = Fixture::node("source-race");
    let outside = Fixture::new("source-race-outside");
    outside.write("sentinel", "outside");
    let plan = preview_cleanup(&fixture.0).unwrap();

    let receipt = execute(&plan, true, false, || {
        fs::remove_dir_all(fixture.0.join("node_modules")).unwrap();
        symlink(&outside.0, fixture.0.join("node_modules")).unwrap();
    })
    .unwrap();

    assert_eq!(receipt.state, "failed");
    assert!(receipt.items[0].message.contains("rolled back"));
    assert!(fixture.0.join("node_modules").is_symlink());
    assert!(outside.0.join("sentinel").exists());
}

#[test]
fn read_only_folders_are_deleted_and_a_half_deleted_item_is_not_restored() {
    use std::os::unix::fs::PermissionsExt;
    let fixture = Fixture::node("read-only");
    let locked = fixture.mkdir("node_modules/dep/locked");
    fixture.write("node_modules/dep/locked/file", "x");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o555)).unwrap();

    let plan = preview_cleanup(&fixture.0).unwrap();
    assert_eq!(
        execute_cleanup_plan(&plan, true, false).unwrap().state,
        "completed"
    );
    let id = list_quarantine(&fixture.0).unwrap().remove(0).id;

    // As a delete that was cut off would leave it.
    let (batch, _) = id.split_once('/').unwrap();
    let manifest = fixture.0.join(TRASH).join(batch).join(TRASH_MANIFEST);
    let text = fs::read_to_string(&manifest).unwrap();
    fs::write(
        &manifest,
        text.replace("\"partial\":false", "\"partial\":true"),
    )
    .unwrap();
    assert!(list_quarantine(&fixture.0).unwrap()[0].partial);
    let error = restore_quarantined(&fixture.0, &id).unwrap_err();
    assert!(error.to_string().contains("partly deleted"), "{error}");

    purge_quarantine(&fixture.0).unwrap();
    assert!(!fixture.0.join(TRASH).exists());
}

#[test]
fn a_cleanup_too_large_to_list_again_moves_nothing_and_leaves_nothing() {
    let fixture = Fixture::new("long-manifest");
    let batch = fixture.mkdir("batch");
    let handle = open_root(&batch).unwrap();
    let entry = |relative_path: String| TrashEntry {
        slot: "000-x".into(),
        relative_path,
        bytes: 0,
        created_at: 0,
        partial: false,
    };
    assert!(write_manifest(&handle, &[entry("x".repeat(MANIFEST_LIMIT as usize))]).is_err());
    assert_eq!(fs::read_dir(&batch).unwrap().count(), 0);
    assert!(write_manifest(&handle, &[entry("x".into())]).is_ok());
}

#[test]
fn a_delete_that_was_cut_off_is_known_by_the_folders_name() {
    let fixture = Fixture::node("cut-off");
    let plan = preview_cleanup(&fixture.0).unwrap();
    execute_cleanup_plan(&plan, true, false).unwrap();
    let id = list_quarantine(&fixture.0).unwrap().remove(0).id;
    let (batch, slot) = id.split_once('/').unwrap();
    let batch = fixture.0.join(TRASH).join(batch);
    fs::rename(batch.join(slot), batch.join(format!("deleting-{slot}"))).unwrap();

    let entry = list_quarantine(&fixture.0).unwrap().remove(0);
    assert!(entry.partial);
    assert!(restore_quarantined(&fixture.0, &entry.id).is_err());
    purge_quarantine(&fixture.0).unwrap();
    assert!(!fixture.0.join(TRASH).exists());
}
