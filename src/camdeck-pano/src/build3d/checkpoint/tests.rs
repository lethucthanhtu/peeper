use serde_json::json;

use super::*;

#[test]
fn stage_checkpoint_is_atomic() {
    let dir = tempfile::tempdir().expect("temp dir");
    let checkpoints = Checkpoints::new(dir.path());
    let data = json!({"cameras": 3});
    checkpoints.save(0, "site", "abc", &data).expect("save");

    assert_eq!(checkpoints.load(0, "site", "abc"), Some(data));
    let names: Vec<String> = std::fs::read_dir(dir.path().join(CHECKPOINT_DIR))
        .expect("checkpoint dir")
        .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["01-site.json"], "no temp file is left behind");
}

#[test]
fn partial_checkpoint_is_ignored() {
    let dir = tempfile::tempdir().expect("temp dir");
    let checkpoints = Checkpoints::new(dir.path());
    checkpoints
        .save(0, "site", "abc", &json!({"a": 1}))
        .expect("save");
    let path = checkpoints.path(0, "site");
    let full = std::fs::read(&path).expect("read");
    std::fs::write(&path, &full[..full.len() / 2]).expect("truncate");

    assert_eq!(checkpoints.load(0, "site", "abc"), None);
}

#[test]
fn checkpoint_of_other_input_is_ignored() {
    let dir = tempfile::tempdir().expect("temp dir");
    let checkpoints = Checkpoints::new(dir.path());
    checkpoints
        .save(0, "site", "abc", &json!({"a": 1}))
        .expect("save");

    assert_eq!(checkpoints.load(0, "site", "other"), None);
    assert_eq!(checkpoints.load(1, "site", "abc"), None);
}

#[test]
fn fingerprint_follows_content() {
    assert_eq!(fingerprint(&json!({"a": 1})), fingerprint(&json!({"a": 1})));
    assert_ne!(fingerprint(&json!({"a": 1})), fingerprint(&json!({"a": 2})));
    assert_eq!(fingerprint(&json!({})).len(), 16);
}
