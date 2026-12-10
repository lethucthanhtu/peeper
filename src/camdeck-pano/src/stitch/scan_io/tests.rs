use super::*;

#[test]
fn paths_outside_the_folder_are_refused() {
    let dir = tempfile::tempdir().expect("dir");
    std::fs::create_dir(dir.path().join("frames")).expect("frames");
    std::fs::write(dir.path().join("frames/00.jpg"), b"x").expect("file");
    let scan = ScanDir::open(dir.path()).expect("open");
    assert!(scan.resolve("frames/00.jpg").is_ok());
    for bad in [
        "",
        "../x.jpg",
        "frames/../../x.jpg",
        "/etc/passwd",
        "C:\\Windows\\win.ini",
        "C:win.ini",
    ] {
        assert!(
            matches!(scan.resolve(bad), Err(StitchError::BadScan(_))),
            "{bad:?}"
        );
    }
    assert!(matches!(
        scan.resolve("frames/missing.jpg"),
        Err(StitchError::BadScan(_))
    ));
}

#[test]
fn a_folder_is_required_and_writes_are_atomic_file_names() {
    let dir = tempfile::tempdir().expect("dir");
    let file = dir.path().join("f.txt");
    std::fs::write(&file, b"x").expect("file");
    assert!(ScanDir::open(&file).is_err());
    assert!(ScanDir::open(&dir.path().join("nope")).is_err());
    let scan = ScanDir::open(dir.path()).expect("open");
    scan.write_atomic("out.bin", b"abc").expect("write");
    assert_eq!(
        std::fs::read(dir.path().join("out.bin")).expect("read"),
        b"abc"
    );
    assert!(!dir.path().join("out.bin.tmp").exists());
    assert!(scan.write_atomic("sub/out.bin", b"x").is_err());
    assert!(scan.write_atomic("../out.bin", b"x").is_err());
}
