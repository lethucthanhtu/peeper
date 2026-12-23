//! A live check refuses a stored path that leaves the scan folder and a folder it cannot write.

use std::path::Path;

use camdeck_pano::manifest::MANIFEST_FILE;

use super::super::*;
use super::fixture::*;

/// Makes the manifest in `dir` say that its one frame is stored at `file`.
fn point_frame_at(dir: &Path, file: &str) {
    let mut manifest = read_manifest(dir).expect("manifest");
    manifest.frames[0].file = file.into();
    let json = manifest.to_json().expect("json");
    std::fs::write(dir.join(MANIFEST_FILE), json).expect("write");
}

#[tokio::test]
async fn a_stored_path_that_leaves_the_folder_is_refused() {
    let tmp = good_scan();
    let other = good_scan();
    let name = other.path().file_name().expect("name").to_string_lossy();
    let absolute = other.path().join("frames/00.jpg");
    for file in [
        format!("../{name}/frames/00.jpg"),
        "frames/../frames/00.jpg".into(),
        absolute.to_string_lossy().into_owned(),
    ] {
        // The picture is there and readable, so only its path can be the reason.
        assert_eq!(
            image::image_dimensions(tmp.path().join(&file)).ok(),
            Some(STORED)
        );
        point_frame_at(tmp.path(), &file);
        let det = detector(Ok(Vec::new()));
        let (out, calls, _) = run(tmp.path(), &det, live(64, 48), at(40)).await;
        assert_eq!(out, Outcome::NotLocated(Reason::FolderMissing), "{file}");
        assert_eq!(calls, 0, "{file}");
        assert_eq!(names(tmp.path()), clean(), "{file}");
    }
}

#[tokio::test]
async fn a_live_file_that_cannot_be_written_is_a_helper_failure_and_leaves_nothing() {
    let tmp = good_scan();
    // A folder that is not empty takes the name, so the file can neither replace nor delete it.
    let taken = tmp.path().join(LIVE_FRAME);
    std::fs::create_dir(&taken).expect("dir");
    std::fs::write(taken.join("keep"), b"x").expect("write");
    let before = names(tmp.path());
    let det = detector(Ok(Vec::new()));
    let (out, calls, _) = run(tmp.path(), &det, live(64, 48), at(40)).await;
    assert_eq!(out, Outcome::NotLocated(Reason::Helper));
    assert_eq!(calls, 0);
    assert_eq!(names(tmp.path()), before, "no half-written file is left");
}
