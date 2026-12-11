use super::*;

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .expect("dir")
        .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn a_write_leaves_only_the_target() {
    let dir = tempfile::tempdir().expect("temp dir");
    let target = dir.path().join("result.json");

    write_atomic(&target, b"one").expect("first write");
    write_atomic(&target, b"two").expect("second write");

    assert_eq!(std::fs::read(&target).expect("read"), b"two");
    assert_eq!(names(dir.path()), ["result.json"]);
}

#[test]
fn another_writers_temp_file_is_not_touched() {
    let dir = tempfile::tempdir().expect("temp dir");
    let target = dir.path().join("result.json");
    let foreign = dir.path().join("result.json.tmp");
    std::fs::write(&foreign, b"another build").expect("foreign temp");

    write_atomic(&target, b"mine").expect("write");

    assert_eq!(std::fs::read(&foreign).expect("read"), b"another build");
    assert_eq!(std::fs::read(&target).expect("read"), b"mine");
}

#[test]
fn a_failed_write_removes_its_temp_file() {
    let dir = tempfile::tempdir().expect("temp dir");
    let target = dir.path().join("result.json");
    std::fs::create_dir(&target).expect("a folder in the way");

    assert!(write_atomic(&target, b"lost").is_err());

    assert_eq!(names(dir.path()), ["result.json"]);
    assert!(target.is_dir());
}
