//! Owner: T4. EZVIZ Studio importer (pure parsers over synthetic or copied files).
//!
//! Arch §6.3. The importer is read-only: it lists folders and opens files with
//! `File::open`, never writes, renames or locks anything inside a Studio folder, and never
//! starts a Studio executable. Device keys (`Key`, `PermanentKey`) and the files in
//! [`NEVER_READ`] never reach any output; no output type has a key field at all.

pub mod ini;
pub mod photo_path;
pub mod play_scene;
pub mod user_config;

use std::ffi::OsString;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

pub use photo_path::parse_photo_path;
pub use play_scene::parse_play_scene;
pub use user_config::parse_user_config;

/// Files the importer must never open: they hold device keys, account names or crash
/// reporter settings (recon studio §4).
pub const NEVER_READ: [&str; 4] = [
    "LocalConfig.xml",
    "LoginTrace.xml",
    "CrashReportConfig.ini",
    "NpfOccupy.xml",
];

const STUDIO_DIR_NAME: &str = "Ezviz Studio";
const STUDIO_INSTALL_DIR: &str = r"E:\Applications\Ezviz Studio";
const USER_CONFIG: &str = "UserConfig.xml";
const APP_CONFIG: &str = "AppConfig.ini";
const DEV_INFO: &str = "DevInfoConfig.ini";
/// Studio config files are a few KiB; anything larger is not a Studio file.
const MAX_FILE_BYTES: u64 = 4 * 1024 * 1024;

/// A camera found in a Studio profile. There is deliberately no key field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedCamera {
    pub name: String,
    pub serial: String,
}

/// The Studio grid: layout size and `(window index, serial)` pairs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedLayout {
    pub layout_count: u8,
    pub slots: Vec<(u8, String)>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportResult {
    pub cameras: Vec<ImportedCamera>,
    pub layout: Option<ImportedLayout>,
    pub photo_path: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ImportError {
    #[error("EZVIZ Studio XML is malformed: {0}")]
    Xml(String),
    #[error("EZVIZ Studio file has an unsupported text encoding")]
    Encoding,
}

/// The files of one Studio profile found under a search root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StudioProfile {
    pub config_dir: PathBuf,
    pub user_config: Option<PathBuf>,
    pub play_scenes: Vec<PathBuf>,
}

/// The serial keys of `[DevInfo]` in `config/DevInfoConfig.ini`. Values are ignored.
pub fn parse_dev_info(ini: &[u8]) -> Vec<String> {
    let Ok(ini) = ini::Ini::from_bytes(ini) else {
        return Vec::new();
    };
    let mut serials: Vec<String> = Vec::new();
    for (key, _) in ini.section("DevInfo") {
        if !key.is_empty() && !serials.iter().any(|s| s.eq_ignore_ascii_case(key)) {
            serials.push(key.to_owned());
        }
    }
    serials
}

/// Looks for a Studio profile in `root` (the Studio folder) or, when the user picked the
/// `config` folder itself, in `root` directly. Only lists directories.
pub fn find_studio_profile(root: &Path) -> Option<StudioProfile> {
    let nested = root.join("config");
    let config_dir = if nested.is_dir() {
        nested
    } else {
        root.to_path_buf()
    };
    let user_config = [root.join(USER_CONFIG), config_dir.join(USER_CONFIG)]
        .into_iter()
        .find(|p| p.is_file());
    let mut play_scenes: Vec<PathBuf> = std::fs::read_dir(&config_dir)
        .ok()?
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|p| p.is_file() && is_play_scene(p))
        .collect();
    play_scenes.sort();
    let has_config = [APP_CONFIG, DEV_INFO]
        .iter()
        .any(|f| config_dir.join(f).is_file());
    if user_config.is_none() && play_scenes.is_empty() && !has_config {
        return None;
    }
    Some(StudioProfile {
        config_dir,
        user_config,
        play_scenes,
    })
}

fn is_play_scene(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let lower = name.to_ascii_lowercase();
    lower.starts_with("playscene_") && lower.ends_with(".ini")
}

/// Reads every importable file of `profile`. Missing files are skipped; a malformed
/// `UserConfig.xml` is an error.
pub fn import_profile(profile: &StudioProfile) -> Result<ImportResult, ImportError> {
    let mut cameras = match profile.user_config.as_deref().and_then(read_studio_file) {
        Some(bytes) => parse_user_config(&bytes)?,
        None => Vec::new(),
    };
    if let Some(bytes) = read_studio_file(&profile.config_dir.join(DEV_INFO)) {
        // DevInfo keys may be full serials or serial suffixes (recon studio §4).
        for serial in parse_dev_info(&bytes) {
            let upper = serial.to_ascii_uppercase();
            let known = cameras
                .iter()
                .any(|c| c.serial.to_ascii_uppercase().ends_with(&upper));
            if !known {
                cameras.push(ImportedCamera {
                    name: serial.clone(),
                    serial,
                });
            }
        }
    }
    let layout = profile
        .play_scenes
        .iter()
        .filter_map(|p| read_studio_file(p))
        .find_map(|bytes| parse_play_scene(&bytes));
    let photo_path =
        read_studio_file(&profile.config_dir.join(APP_CONFIG)).and_then(|b| parse_photo_path(&b));
    Ok(ImportResult {
        cameras,
        layout,
        photo_path,
    })
}

/// Opens `path` read-only and returns its bytes. Refuses every [`NEVER_READ`] file and
/// anything larger than a Studio config file could be.
fn read_studio_file(path: &Path) -> Option<Vec<u8>> {
    let name = path.file_name()?.to_str()?;
    if NEVER_READ.iter().any(|n| n.eq_ignore_ascii_case(name)) {
        return None;
    }
    let file = File::open(path).ok()?;
    if file.metadata().ok()?.len() > MAX_FILE_BYTES {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(MAX_FILE_BYTES).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

/// Existing Studio folders, in this order: `%APPDATA%`, `%LOCALAPPDATA%`, `%ProgramData%`,
/// `E:\Applications\Ezviz Studio`, `%ProgramFiles(x86)%`, `%ProgramFiles%` (each joined
/// with `Ezviz Studio` where it comes from the environment).
pub fn default_search_roots() -> Vec<PathBuf> {
    search_roots_with(|key| std::env::var_os(key), Path::new(STUDIO_INSTALL_DIR))
}

fn search_roots_with(env: impl Fn(&str) -> Option<OsString>, install_dir: &Path) -> Vec<PathBuf> {
    let from_env = |key: &str| {
        env(key)
            .filter(|v| !v.is_empty())
            .map(|v| PathBuf::from(v).join(STUDIO_DIR_NAME))
    };
    let candidates = [
        from_env("APPDATA"),
        from_env("LOCALAPPDATA"),
        from_env("ProgramData"),
        Some(install_dir.to_path_buf()),
        from_env("ProgramFiles(x86)"),
        from_env("ProgramFiles"),
    ];
    let mut roots: Vec<PathBuf> = Vec::new();
    for candidate in candidates.into_iter().flatten() {
        if candidate.is_dir() && !roots.contains(&candidate) {
            roots.push(candidate);
        }
    }
    roots
}

#[cfg(test)]
mod tests {
    use super::*;

    const SENTINEL: &str = "SENTINEL-7f3a9c-DO-NOT-LEAK";
    const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/studio");

    #[test]
    fn dev_info_returns_keys_only() {
        let serials = parse_dev_info(include_bytes!(
            "../../../../tests/fixtures/studio/DevInfoConfig.ini"
        ));
        assert_eq!(serials, vec!["FAKESN0001", "FAKESN0003"]);
        assert!(!format!("{serials:?}").contains("SENTINEL"));
        assert!(parse_dev_info(b"\xFF\xFEa").is_empty());
    }

    #[test]
    fn default_roots_only_existing_dirs() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path();
        for dir in ["roaming", "programdata", "pf"] {
            std::fs::create_dir_all(base.join(dir).join(STUDIO_DIR_NAME)).unwrap();
        }
        let install = base.join("install");
        std::fs::create_dir_all(&install).unwrap();
        let env = |key: &str| -> Option<OsString> {
            let dir = match key {
                "APPDATA" => "roaming",
                "LOCALAPPDATA" => "local", // no Studio folder here
                "ProgramData" => "programdata",
                "ProgramFiles(x86)" => return Some(OsString::new()), // empty: skipped
                "ProgramFiles" => "pf",
                _ => return None,
            };
            Some(base.join(dir).into_os_string())
        };
        assert_eq!(
            search_roots_with(env, &install),
            vec![
                base.join("roaming").join(STUDIO_DIR_NAME),
                base.join("programdata").join(STUDIO_DIR_NAME),
                install.clone(),
                base.join("pf").join(STUDIO_DIR_NAME),
            ]
        );
        assert!(search_roots_with(|_| None, &base.join("missing")).is_empty());
    }

    #[test]
    fn profile_finder_never_opens_forbidden_files() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join(STUDIO_DIR_NAME);
        let config = root.join("config");
        std::fs::create_dir_all(&config).unwrap();
        let fixtures = Path::new(FIXTURES);
        for file in [APP_CONFIG, DEV_INFO, "PlayScene_fakeuser.ini"] {
            std::fs::copy(fixtures.join(file), config.join(file)).unwrap();
        }
        std::fs::copy(fixtures.join(USER_CONFIG), root.join(USER_CONFIG)).unwrap();
        // Forbidden files full of secrets, in both places the finder looks.
        for dir in [&root, &config] {
            for file in NEVER_READ {
                std::fs::write(
                    dir.join(file),
                    format!("<UserData><Device Name=\"{SENTINEL}\" Serial=\"{SENTINEL}\"/></UserData>\n[DevInfo]\n{SENTINEL}=1\n"),
                )
                .unwrap();
            }
            assert!(read_studio_file(&dir.join("localconfig.XML")).is_none());
        }

        let profile = find_studio_profile(&root).unwrap();
        assert_eq!(profile.config_dir, config);
        assert_eq!(profile.user_config, Some(root.join(USER_CONFIG)));
        assert_eq!(
            profile.play_scenes,
            vec![config.join("PlayScene_fakeuser.ini")]
        );

        let result = import_profile(&profile).unwrap();
        assert!(!format!("{result:?}").contains("SENTINEL"));
        let serials: Vec<&str> = result.cameras.iter().map(|c| c.serial.as_str()).collect();
        assert_eq!(serials, ["FAKESN0001", "FAKESN0002", "FAKESN0003"]);
        assert_eq!(result.layout.unwrap().layout_count, 4);
        assert_eq!(result.photo_path, Some(PathBuf::from(r"E:\Photos\Studio")));
    }

    #[test]
    fn empty_or_missing_folder_is_not_a_profile() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(find_studio_profile(tmp.path()), None);
        assert_eq!(find_studio_profile(&tmp.path().join("missing")), None);
    }
}
