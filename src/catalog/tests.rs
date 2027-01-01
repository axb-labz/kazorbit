use super::*;

#[test]
fn removal_only_removes_catalog_row() {
    let root = std::env::temp_dir().join(unique_id("remove"));
    let project = root.join("source");
    fs::create_dir_all(&project).unwrap();
    fs::write(project.join("important.txt"), b"keep me").unwrap();
    let mut catalog = Catalog::open(&root.join("catalog.sqlite")).unwrap();
    let entry = catalog.add_folder(&project).unwrap();
    assert!(catalog.remove_project(&entry.id).unwrap());
    assert_eq!(fs::read(project.join("important.txt")).unwrap(), b"keep me");
    assert!(catalog
        .list_projects(None, None, SortOrder::Name)
        .unwrap()
        .is_empty());
    // Windows cannot delete the catalog while it is open.
    let _ = fs::remove_dir_all(root);
}

#[test]
fn cancelling_part_way_keeps_what_was_imported_and_nothing_else_changes() {
    let root = std::env::temp_dir().join(unique_id("cancel-midway"));
    for index in 0..20 {
        let project = root.join(format!("project-{index:02}"));
        fs::create_dir_all(&project).unwrap();
        fs::write(project.join("package.json"), "{}").unwrap();
    }
    let mut catalog = Catalog::open(&root.join("catalog.sqlite")).unwrap();
    let cancel = AtomicBool::new(false);
    let report = catalog
        .scan_with_progress(&root, Some(1), &[], &cancel, |progress| {
            assert_eq!((progress.candidates, progress.imported), (20, 1));
            cancel.store(true, Ordering::SeqCst);
        })
        .unwrap();

    assert!(report.canceled);
    assert_eq!(report.projects.len(), 1);
    assert_eq!(
        fs::read(root.join("project-19/package.json")).unwrap(),
        b"{}"
    );
    drop(catalog);
    let _ = fs::remove_dir_all(root);
}
