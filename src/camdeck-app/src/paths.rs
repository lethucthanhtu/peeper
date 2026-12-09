//! App paths resolved from DataDir.
//!
//! There is no fallback to `%APPDATA%` or any other C: location. When the data directory
//! cannot be created or written, the error carries the path, the UI shows it in a message
//! box and `main` exits with code 2.

use std::ffi::OsString;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use camdeck_config::paths::DataDir;

/// A failure that stops the app before the window opens.
#[derive(Debug)]
pub enum StartupError {
    /// `path` is the data directory (or `.` when the executable folder is unknown).
    DataDir { path: PathBuf, source: io::Error },
}

impl fmt::Display for StartupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StartupError::DataDir { path, source } => {
                write!(
                    f,
                    "data directory {} is not writable: {source}",
                    path.display()
                )
            }
        }
    }
}

impl std::error::Error for StartupError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            StartupError::DataDir { source, .. } => Some(source),
        }
    }
}

/// The user's Videos folder (`%USERPROFILE%\Videos`), if the profile is known. Clip export
/// only uses it when the folder policy accepts it (any full path; drive C: is allowed with a warning).
pub fn videos_dir() -> Option<PathBuf> {
    videos_dir_from(std::env::var_os("USERPROFILE"))
}

fn videos_dir_from(profile: Option<OsString>) -> Option<PathBuf> {
    profile
        .filter(|p| !p.is_empty())
        .map(|p| PathBuf::from(p).join("Videos"))
}

/// Resolves the data directory from `CAMDECK_HOME` or `<exe dir>\data` and makes sure it is
/// writable.
///
/// If the executable path cannot be determined and `CAMDECK_HOME` is not set, the result is
/// `StartupError::DataDir` with path `.` and the `current_exe` error as the source.
pub fn data_dir() -> Result<DataDir, StartupError> {
    let env_home = std::env::var_os("CAMDECK_HOME");
    let env_set = env_home.as_ref().is_some_and(|h| !h.is_empty());
    let exe_dir = std::env::current_exe().and_then(|exe| {
        exe.parent()
            .map(Path::to_path_buf)
            .ok_or_else(|| io::Error::other("executable path has no parent directory"))
    });
    match exe_dir {
        Ok(dir) => data_dir_from(env_home, &dir),
        // The executable folder is only needed when CAMDECK_HOME is absent.
        Err(_) if env_set => data_dir_from(env_home, Path::new(".")),
        Err(source) => Err(StartupError::DataDir {
            path: PathBuf::from("."),
            source,
        }),
    }
}

/// Testable core of [`data_dir`]: resolve, then create and probe the directory.
pub fn data_dir_from(env_home: Option<OsString>, exe_dir: &Path) -> Result<DataDir, StartupError> {
    let dir = DataDir::resolve(env_home, exe_dir);
    dir.ensure_writable().map_err(|e| StartupError::DataDir {
        path: e.path,
        source: e.source,
    })?;
    Ok(dir)
}

/// First line of the message box shown when the data directory is not writable (Vietnamese default).
pub const DATA_DIR_ERROR: &str = "Không ghi được vào thư mục dữ liệu:";

/// Full message box text: the localized first line, then the offending path.
pub fn data_dir_error_text(path: &Path) -> String {
    format!("{}\n{}", crate::i18n::data_dir_error(), path.display())
}

/// Shows the data-directory error in a modal message box.
pub fn show_data_dir_error(path: &Path) {
    crate::single_instance::message_box_error(crate::brand::APP_NAME, &data_dir_error_text(path));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn videos_dir_is_under_the_profile() {
        assert_eq!(
            videos_dir_from(Some(r"D:\Users\a".into())),
            Some(PathBuf::from(r"D:\Users\a\Videos"))
        );
        assert_eq!(videos_dir_from(Some("".into())), None);
        assert_eq!(videos_dir_from(None), None);
    }

    #[test]
    fn startup_refuses_unwritable_data_dir() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("not-a-dir");
        std::fs::write(&file, b"x").unwrap();
        let bad = file.join("sub");

        let err = data_dir_from(Some(bad.clone().into_os_string()), Path::new("E:\\unused"))
            .expect_err("a path below a regular file cannot be a data dir");
        let StartupError::DataDir { path, .. } = err;
        assert_eq!(path, bad);
    }

    #[test]
    fn data_dir_uses_env_home_and_is_writable() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("sub");

        let dir = data_dir_from(Some(home.clone().into_os_string()), Path::new("E:\\unused"))
            .expect("fresh directory is writable");
        assert_eq!(dir.root(), home.as_path());
        assert!(home.is_dir());
    }

    #[test]
    fn error_text_names_path() {
        let path = Path::new("E:\\data\\camdeck");
        let text = data_dir_error_text(path);
        assert!(text.starts_with(DATA_DIR_ERROR));
        assert!(text.ends_with("E:\\data\\camdeck"));
        assert_eq!(text.lines().count(), 2);
    }

    #[test]
    fn startup_error_display_names_path_and_cause() {
        let err = StartupError::DataDir {
            path: PathBuf::from("E:\\d"),
            source: io::Error::other("denied"),
        };
        let text = err.to_string();
        assert!(text.contains("E:\\d"));
        assert!(text.contains("denied"));
        assert!(std::error::Error::source(&err).is_some());
    }
}
