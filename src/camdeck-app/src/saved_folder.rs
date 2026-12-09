//! Saved files and the folder they are in (audit UX-45).
//!
//! A banner says "Snapshot saved: <path>" or "Recording saved: <path>". The path is kept next to
//! the banner text in [`SavedPaths`], so the toast can offer **Open folder**
//! (`ui::toast_action::open_folder_button`) and the button comes back as
//! [`crate::state::Msg::OpenFolderOf`]. [`folder_effects`] turns that path into the existing
//! [`Effect::OpenFolder`], so there is no second way to open Explorer. Snapshots and saved alarm
//! pictures report through [`snapshot_done`]; recordings remember their path when they stop. A
//! clip export has its own notice with the same button (`crate::clip`).

use std::path::{Path, PathBuf};

use camdeck_core::error::Error;

use crate::state::{Banner, BannerKind, Effect, Msg};

/// How many saved paths are kept. A banner that was closed has no use for its path, and few
/// banners are on screen at once.
const KEEP: usize = 8;

/// The folder to show for `path`: the folder itself when it is one, else the folder that holds
/// the file. `None` for a bare file name, which has no folder to show.
fn folder_of(path: &Path) -> Option<&Path> {
    if path.is_dir() {
        return Some(path);
    }
    path.parent().filter(|p| !p.as_os_str().is_empty())
}

/// What opening the folder of `path` asks the shell to do.
pub fn folder_effects(path: &Path) -> Vec<Effect> {
    folder_of(path)
        .map(|dir| Effect::OpenFolder(dir.to_path_buf()))
        .into_iter()
        .collect()
}

/// What a snapshot (live or playback) or a saved alarm picture reports: the saved file, which
/// raises the banner and keeps its path for **Open folder**, or why it failed.
pub fn snapshot_done(result: Result<PathBuf, Error>) -> Msg {
    match result {
        Ok(path) => Msg::FileSaved(crate::i18n::snapshot_saved(&path), path),
        Err(e) => Msg::Banner(Banner {
            kind: BannerKind::Error,
            text: crate::i18n::snapshot_failed(&e),
        }),
    }
}

/// The file behind each "saved" banner, by banner text, newest last.
#[derive(Clone, Debug, Default)]
pub struct SavedPaths(Vec<(String, PathBuf)>);

impl SavedPaths {
    /// Remembers the file behind a banner. A repeated text takes the newest path.
    pub fn remember(&mut self, text: String, path: PathBuf) {
        self.0.retain(|(t, _)| *t != text);
        self.0.push((text, path));
        if self.0.len() > KEEP {
            self.0.remove(0);
        }
    }

    /// The file behind the banner with this text, if it was saved with one.
    pub fn path_of(&self, text: &str) -> Option<&Path> {
        self.0
            .iter()
            .find(|(t, _)| t == text)
            .map(|(_, p)| p.as_path())
    }
}

#[cfg(test)]
mod tests {
    use camdeck_config::model::{Config, Layout};
    use camdeck_config::paths::DataDir;
    use camdeck_core::ids::DeviceId;

    use super::*;
    use crate::state::{AppState, RecordEvent, update};

    fn state() -> AppState {
        let dir = DataDir::resolve(Some(r"E:\data".into()), Path::new(r"E:\unused"));
        AppState::new(&dir, &Config::default(), Layout::default())
    }

    #[test]
    fn a_saved_file_opens_the_folder_it_is_in() {
        let fx = folder_effects(Path::new(r"E:\Videos\cam-1.mp4"));
        assert!(matches!(
            fx.as_slice(),
            [Effect::OpenFolder(d)] if d == Path::new(r"E:\Videos")
        ));
    }

    #[test]
    fn a_folder_opens_itself() {
        let dir = std::env::temp_dir();
        let fx = folder_effects(&dir);
        assert!(matches!(fx.as_slice(), [Effect::OpenFolder(d)] if *d == dir));
    }

    #[test]
    fn a_bare_file_name_has_no_folder_to_open() {
        assert!(folder_effects(Path::new("cam-1.mp4")).is_empty());
        assert!(folder_effects(Path::new("")).is_empty());
    }

    #[test]
    fn the_path_is_found_by_the_banner_text() {
        let mut saved = SavedPaths::default();
        saved.remember("Saved: a".into(), PathBuf::from(r"E:\s\a.jpg"));
        assert_eq!(saved.path_of("Saved: a"), Some(Path::new(r"E:\s\a.jpg")));
        assert_eq!(saved.path_of("Saved: b"), None);
    }

    #[test]
    fn the_same_text_takes_the_newest_path() {
        let mut saved = SavedPaths::default();
        saved.remember("Saved".into(), PathBuf::from(r"E:\old.jpg"));
        saved.remember("Saved".into(), PathBuf::from(r"E:\new.jpg"));
        assert_eq!(saved.path_of("Saved"), Some(Path::new(r"E:\new.jpg")));
        assert_eq!(saved.0.len(), 1);
    }

    #[test]
    fn only_the_newest_few_paths_are_kept() {
        let mut saved = SavedPaths::default();
        for i in 0..KEEP + 3 {
            saved.remember(format!("t{i}"), PathBuf::from(format!(r"E:\{i}.jpg")));
        }
        assert_eq!(saved.0.len(), KEEP);
        assert_eq!(saved.path_of("t0"), None);
        assert!(saved.path_of(&format!("t{}", KEEP + 2)).is_some());
    }

    #[test]
    fn open_folder_of_asks_for_the_folder_of_the_file() {
        let mut st = state();
        let fx = update(&mut st, Msg::OpenFolderOf(PathBuf::from(r"E:\s\a.jpg")));
        assert!(matches!(fx.as_slice(), [Effect::OpenFolder(d)] if d == Path::new(r"E:\s")));
    }

    #[test]
    fn a_saved_file_raises_a_success_banner_and_keeps_its_path() {
        let mut st = state();
        let path = PathBuf::from(r"E:\s\a.jpg");
        let fx = update(&mut st, Msg::FileSaved("Saved: a".into(), path.clone()));
        assert!(fx.is_empty());
        assert_eq!(st.banners.len(), 1);
        assert_eq!(st.banners[0].kind, BannerKind::Success);
        assert_eq!(
            st.saved_paths.path_of(&st.banners[0].text),
            Some(path.as_path())
        );
    }

    #[test]
    fn a_saved_recording_keeps_its_path_next_to_its_banner() {
        let mut st = state();
        let path = PathBuf::from(r"E:\r\cam.mp4");
        let cam = DeviceId::lan("a");
        update(
            &mut st,
            Msg::Recording(cam, RecordEvent::Saved(Some(path.clone()))),
        );
        let text = st.banners[0].text.clone();
        assert_eq!(st.saved_paths.path_of(&text), Some(path.as_path()));
    }

    #[test]
    fn a_saved_snapshot_keeps_its_path_next_to_its_banner() {
        let mut st = state();
        let path = PathBuf::from(r"E:\s\Porch.jpg");
        update(&mut st, snapshot_done(Ok(path.clone())));
        assert_eq!(st.banners[0].kind, BannerKind::Success);
        assert_eq!(st.banners[0].text, crate::i18n::snapshot_saved(&path));
        assert_eq!(
            st.saved_paths.path_of(&st.banners[0].text),
            Some(path.as_path())
        );
    }

    #[test]
    fn a_failed_snapshot_is_an_error_banner_with_no_path() {
        let mut st = state();
        update(&mut st, snapshot_done(Err(Error::Io("disk full".into()))));
        assert_eq!(st.banners[0].kind, BannerKind::Error);
        assert_eq!(st.saved_paths.path_of(&st.banners[0].text), None);
    }

    #[test]
    fn recordings_have_their_own_default_folder() {
        let st = state();
        assert_eq!(st.record_dir(), Path::new(r"E:\data\recordings"));
        assert_ne!(st.record_dir(), st.snapshot_dir());
    }
}
