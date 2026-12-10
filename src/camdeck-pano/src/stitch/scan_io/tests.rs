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

fn write_png(path: &Path, w: u32, h: u32) {
    image::RgbImage::new(w, h).save(path).expect("png");
}

#[test]
fn pictures_over_the_size_caps_are_refused_before_decoding() {
    let dir = tempfile::tempdir().expect("dir");
    write_png(&dir.path().join("a.png"), 64, 48);
    write_png(&dir.path().join("big.png"), 200, 100);
    let mut scan = ScanDir::open(dir.path()).expect("open");
    scan.set_limits(Limits {
        max_image_pixels: 10_000,
        max_total_pixels: 3 * 64 * 48,
        ..Limits::default()
    });
    assert_eq!(
        scan.read_image("a.png").expect("fits").dimensions(),
        (64, 48)
    );
    assert!(matches!(
        scan.read_image("big.png"),
        Err(StitchError::BadScan(m)) if m.contains("pixels")
    ));
    // The total budget: two more small pictures fit (3 in all), the next does not.
    scan.read_image("a.png").expect("second");
    scan.read_image("a.png").expect("third");
    assert!(matches!(
        scan.read_image("a.png"),
        Err(StitchError::BadScan(m)) if m.contains("budget")
    ));
}

#[test]
fn an_oversized_manifest_is_refused() {
    let dir = tempfile::tempdir().expect("dir");
    let mut text = String::from("{\"version\":1,\"pad\":\"");
    text.push_str(&"x".repeat(MAX_MANIFEST_BYTES as usize));
    text.push_str("\"}");
    std::fs::write(dir.path().join(MANIFEST_FILE), text).expect("file");
    let scan = ScanDir::open(dir.path()).expect("open");
    assert!(matches!(
        scan.manifest(),
        Err(StitchError::BadScan(m)) if m.contains("larger")
    ));
}

#[test]
fn a_link_that_leads_out_of_the_folder_is_refused() {
    let dir = tempfile::tempdir().expect("dir");
    let outside = tempfile::tempdir().expect("outside");
    std::fs::write(outside.path().join("secret.jpg"), b"x").expect("file");
    let link = dir.path().join("link.jpg");
    #[cfg(windows)]
    let made = std::os::windows::fs::symlink_file(outside.path().join("secret.jpg"), &link);
    #[cfg(unix)]
    let made = std::os::unix::fs::symlink(outside.path().join("secret.jpg"), &link);
    if made.is_err() {
        // Creating links needs a privilege on Windows; nothing to check without it.
        return;
    }
    let scan = ScanDir::open(dir.path()).expect("open");
    assert!(matches!(
        scan.resolve("link.jpg"),
        Err(StitchError::BadScan(_))
    ));
}
