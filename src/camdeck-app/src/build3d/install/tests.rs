//! Tests for the site file install (a temp folder, synthetic bytes).

use super::*;

#[test]
fn paths_sit_under_the_sitemap_folder() {
    let root = Path::new("data");
    assert_eq!(site_path(root), root.join("sitemap").join("site.json"));
    assert_eq!(work_dir(root), root.join("sitemap").join("build3d"));
}

#[test]
fn a_missing_file_reads_as_none() {
    let dir = tempfile::tempdir().expect("tempdir");
    assert_eq!(
        FsSiteInstall::new(dir.path()).current().expect("read"),
        None
    );
}

#[test]
fn install_creates_the_folder_and_replaces_the_bytes() {
    let dir = tempfile::tempdir().expect("tempdir");
    let site = FsSiteInstall::new(dir.path());
    site.install(b"first").expect("install");
    assert_eq!(site.current().expect("read"), Some(b"first".to_vec()));
    site.install(b"second").expect("install");
    assert_eq!(site.current().expect("read"), Some(b"second".to_vec()));
    assert_eq!(site.path(), site_path(dir.path()));
}

#[test]
fn an_empty_install_is_refused_and_the_file_stays() {
    let dir = tempfile::tempdir().expect("tempdir");
    let site = FsSiteInstall::new(dir.path());
    site.install(b"keep").expect("install");
    assert!(site.install(b"").is_err());
    assert_eq!(site.current().expect("read"), Some(b"keep".to_vec()));
}

#[test]
fn a_staged_install_reads_the_disk_but_never_writes_it() {
    let dir = tempfile::tempdir().expect("tempdir");
    FsSiteInstall::new(dir.path()).install(b"2d").expect("seed");
    let staged = StagedInstall::new(dir.path());
    assert_eq!(staged.current().expect("read"), Some(b"2d".to_vec()));
    staged.install(b"3d").expect("stage");
    assert_eq!(std::fs::read(site_path(dir.path())).expect("disk"), b"2d");
    assert_eq!(staged.take(), Some(b"3d".to_vec()));
    assert_eq!(staged.take(), None);
}

#[test]
fn removing_the_work_folder_deletes_its_files_and_forgives_a_missing_one() {
    let dir = tempfile::tempdir().expect("tempdir");
    remove_work(dir.path()).expect("nothing to remove");
    let work = work_dir(dir.path());
    std::fs::create_dir_all(work.join("checkpoints")).expect("mkdir");
    std::fs::write(work.join("result.json"), b"{}").expect("write");
    FsSiteInstall::new(dir.path()).install(b"2d").expect("seed");
    remove_work(dir.path()).expect("remove");
    assert!(!work.exists());
    assert!(
        site_path(dir.path()).exists(),
        "the site file is not the work folder"
    );
}
