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
fn a_new_checkpoint_replaces_a_stale_one() {
    let dir = tempfile::tempdir().expect("temp dir");
    let checkpoints = Checkpoints::new(dir.path());
    std::fs::create_dir_all(checkpoints.path(0, "site").parent().expect("parent")).expect("dir");
    std::fs::write(checkpoints.path(0, "site"), b"{broken").expect("corrupt");
    checkpoints
        .save(0, "site", "old", &json!({"a": 1}))
        .expect("save over a corrupt file");
    checkpoints
        .save(0, "site", "new", &json!({"a": 2}))
        .expect("save over a stale file");

    assert_eq!(checkpoints.load(0, "site", "old"), None);
    assert_eq!(checkpoints.load(0, "site", "new"), Some(json!({"a": 2})));
}

#[test]
fn fingerprint_follows_content() {
    assert_eq!(fingerprint(&json!({"a": 1})), fingerprint(&json!({"a": 1})));
    assert_ne!(fingerprint(&json!({"a": 1})), fingerprint(&json!({"a": 2})));
    assert_eq!(fingerprint(&json!({})).len(), 16);
}

#[test]
fn checkpoint_key_covers_resolution_and_stage_version() {
    let input = json!({"a": 1});
    let key = checkpoint_key(&input, Resolution::Full, 1);

    assert_eq!(key, checkpoint_key(&json!({"a": 1}), Resolution::Full, 1));
    assert_ne!(key, checkpoint_key(&input, Resolution::Half, 1));
    assert_ne!(key, checkpoint_key(&input, Resolution::Full, 2));
    assert_ne!(key, checkpoint_key(&json!({"a": 2}), Resolution::Full, 1));
}
