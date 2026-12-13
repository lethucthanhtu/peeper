//! Which build stages ran and which finished, read from what the helper left behind.
//!
//! Nothing here lists the stages: a stage counts as started when the helper reported progress
//! for it and as completed when it saved its checkpoint (`NN-name.json`). A new stage in the
//! helper's pipeline shows up without a change here.

use std::path::Path;

use serde::Serialize;

/// One stage of the build.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Stage {
    /// The stage's name as the helper gives it.
    pub name: String,
    /// The helper reported progress for it or saved its checkpoint.
    pub started: bool,
    /// The helper saved its checkpoint.
    pub completed: bool,
}

/// The stages in pipeline order: checkpointed stages by their number, then stages that only
/// reported progress, in the order they did.
pub fn collect(reported: &[String], checkpoint_dir: &Path) -> Vec<Stage> {
    let mut stages: Vec<Stage> = checkpointed(checkpoint_dir)
        .into_iter()
        .map(|name| Stage {
            name,
            started: true,
            completed: true,
        })
        .collect();
    for name in reported {
        if !stages.iter().any(|s| &s.name == name) {
            stages.push(Stage {
                name: name.clone(),
                started: true,
                completed: false,
            });
        }
    }
    stages
}

/// Names of the stages with a checkpoint file in `dir`, by stage number.
fn checkpointed(dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found: Vec<(u32, String)> = entries
        .filter_map(Result::ok)
        .filter_map(|e| parse(&e.file_name().to_string_lossy()))
        .collect();
    found.sort();
    found.into_iter().map(|(_, name)| name).collect()
}

/// `NN-name.json` as `(NN, name)`.
fn parse(file: &str) -> Option<(u32, String)> {
    let (number, rest) = file.strip_suffix(".json")?.split_once('-')?;
    let number = number.parse().ok()?;
    (!rest.is_empty()).then(|| (number, rest.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_checkpoint_names() {
        assert_eq!(parse("01-site.json"), Some((1, "site".into())));
        assert_eq!(parse("12-two-words.json"), Some((12, "two-words".into())));
        assert_eq!(parse("site.json"), None);
        assert_eq!(parse("01-.json"), None);
        assert_eq!(parse("xx-site.json"), None);
        assert_eq!(parse("01-site.tmp"), None);
    }

    #[test]
    fn checkpoints_complete_and_progress_only_starts() {
        let dir = tempfile::tempdir().expect("temp dir");
        for file in ["02-poses.json", "01-site.json", "notes.txt"] {
            std::fs::write(dir.path().join(file), b"{}").expect("write");
        }
        let reported = ["site", "poses", "mesh"].map(String::from);
        let stages = collect(&reported, dir.path());
        let summary: Vec<(&str, bool, bool)> = stages
            .iter()
            .map(|s| (s.name.as_str(), s.started, s.completed))
            .collect();
        assert_eq!(
            summary,
            [
                ("site", true, true),
                ("poses", true, true),
                ("mesh", true, false)
            ]
        );
    }

    #[test]
    fn no_folder_means_only_reported_stages() {
        let stages = collect(&["site".into()], Path::new("no/such/folder"));
        assert_eq!(stages.len(), 1);
        assert!(stages[0].started && !stages[0].completed);
    }
}
