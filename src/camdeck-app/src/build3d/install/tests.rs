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
