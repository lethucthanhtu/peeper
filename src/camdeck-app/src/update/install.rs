//! Which MSI may be installed, and into which folder (ADR-0035).

use std::path::{Path, PathBuf};

use super::UpdateError;

/// The UpgradeCode of every Peeper MSI (`installer/peeper.wxs`). It never changes.
pub const UPGRADE_CODE: &str = "3B8E6C1A-52D4-4F0B-9A7E-6D2C1F48B930";
/// The product name of every Peeper MSI.
pub const PRODUCT_NAME: &str = "Peeper";

/// What an MSI says it is (its `Property` table).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MsiIdentity {
    pub upgrade_code: String,
    pub product_name: String,
}

/// Accepts only a Peeper package: the same UpgradeCode (case and braces ignored) and the same
/// product name. Anything else would install a different product next to Peeper.
pub fn check_identity(id: &MsiIdentity) -> Result<(), UpdateError> {
    let code = id
        .upgrade_code
        .trim()
        .trim_start_matches('{')
        .trim_end_matches('}');
    if code.eq_ignore_ascii_case(UPGRADE_CODE) && id.product_name.trim() == PRODUCT_NAME {
        Ok(())
    } else {
        Err(UpdateError::WrongPackage)
    }
}

/// The Windows Installer facts the update needs. The Windows one is `WinMsi`; tests use fakes.
pub trait MsiApi: Send + Sync {
    /// Reads the UpgradeCode and ProductName of the MSI file at `msi`.
    fn identity(&self, msi: &Path) -> Result<MsiIdentity, String>;
    /// The install folder Windows Installer has registered for Peeper, if any.
    fn registered_folder(&self) -> Option<PathBuf>;
}

/// The default [`MsiApi`]: knows nothing, so no package passes [`check_identity`].
pub struct NoMsi;

impl MsiApi for NoMsi {
    fn identity(&self, _msi: &Path) -> Result<MsiIdentity, String> {
        Err("no Windows Installer access".to_owned())
    }

    fn registered_folder(&self) -> Option<PathBuf> {
        None
    }
}

/// Reads the MSI's identity and checks it; an MSI that cannot be read is refused.
pub fn verify_package(api: &dyn MsiApi, msi: &Path) -> Result<(), UpdateError> {
    match api.identity(msi) {
        Ok(id) => check_identity(&id),
        Err(e) => {
            tracing::warn!(error = %e, "cannot read the update package");
            Err(UpdateError::WrongPackage)
        }
    }
}

/// Where the update goes: the folder of the running `exe`. Returns it with `true` when the
/// folder Windows Installer registered is a different one (a moved or hand-copied install);
/// the running copy wins, because that is the one the user starts.
pub fn install_folder(exe: &Path, registered: Option<&Path>) -> (PathBuf, bool) {
    let folder = exe.parent().map_or_else(PathBuf::new, Path::to_path_buf);
    let disagree = registered.is_some_and(|r| !same_folder(r, &folder));
    (folder, disagree)
}

/// `true` for a developer build, which must never upgrade itself with an installer: the exe
/// sits under a cargo target folder, the version is not a release (`1.2.3`), or a `Cargo.toml`
/// sits in the exe's folder or above it while the registered Peeper install (`registered`, its
/// INSTALLFOLDER) is not this exe's folder. Another install on the machine does not count.
/// `has_file` answers whether a file exists, so tests need no disk.
pub fn is_dev_build(
    exe: &Path,
    version: &str,
    registered: Option<&Path>,
    has_file: &dyn Fn(&Path) -> bool,
) -> bool {
    let release = matches!(super::Version::parse(version), Some((_, false)));
    let folders = || exe.ancestors().skip(1);
    let in_target = folders().any(|d| {
        d.file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("target"))
            || has_file(&d.join("CACHEDIR.TAG"))
            || has_file(&d.join(".rustc_info.json"))
    });
    let installed_here =
        registered.is_some_and(|r| exe.parent().is_some_and(|d| same_folder(r, d)));
    let beside_sources = !installed_here && folders().any(|d| has_file(&d.join("Cargo.toml")));
    !release || in_target || beside_sources
}

/// Compares two Windows folders: case-insensitive, trailing separators ignored.
fn same_folder(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| {
        p.to_string_lossy()
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_lowercase()
    };
    norm(a) == norm(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(code: &str, name: &str) -> MsiIdentity {
        MsiIdentity {
            upgrade_code: code.to_owned(),
            product_name: name.to_owned(),
        }
    }

    fn files(list: &'static [&'static str]) -> impl Fn(&Path) -> bool {
        move |p: &Path| list.iter().any(|f| same_folder(p, Path::new(f)))
    }

    #[test]
    fn an_installed_release_is_not_a_dev_build() {
        let exe = Path::new(r"D:\Apps\Peeper\peeper.exe");
        let here = Some(Path::new(r"d:\apps\peeper\"));
        assert!(!is_dev_build(exe, "0.3.0", here, &files(&[])));
        // A copied install without registration is still a release.
        assert!(!is_dev_build(exe, "0.3.0", None, &files(&[])));
    }

    #[test]
    fn cargo_output_and_source_trees_are_dev_builds() {
        let none = files(&[]);
        let reg = Some(Path::new(r"D:\Apps\Peeper"));
        let plain = Path::new(r"D:\Apps\Peeper\peeper.exe");
        // Under `target\`.
        let exe = Path::new(r"D:\src\peeper\target\release\peeper.exe");
        assert!(is_dev_build(exe, "0.3.0", reg, &none));
        // Under a custom CARGO_TARGET_DIR, found by the files cargo writes there.
        let exe = Path::new(r"E:\Build\peeper\release\peeper.exe");
        let tagged = files(&[r"E:\Build\peeper\CACHEDIR.TAG"]);
        assert!(is_dev_build(exe, "0.3.0", reg, &tagged));
        let info = files(&[r"E:\Build\peeper\.rustc_info.json"]);
        assert!(is_dev_build(exe, "0.3.0", reg, &info));
        // A pre-release or unparsable version.
        assert!(is_dev_build(plain, "0.4.0-rc.1", reg, &none));
        assert!(is_dev_build(plain, "dev", reg, &none));
        // Beside Cargo.toml with no package registered, or one registered in another folder;
        // a package registered in this very folder is a real install.
        let exe = Path::new(r"D:\src\peeper\dist\peeper.exe");
        let manifest = files(&[r"D:\src\peeper\Cargo.toml"]);
        assert!(is_dev_build(exe, "0.3.0", None, &manifest));
        assert!(is_dev_build(exe, "0.3.0", reg, &manifest));
        let dist = Some(Path::new(r"D:\src\peeper\dist"));
        assert!(!is_dev_build(exe, "0.3.0", dist, &manifest));
    }

    #[test]
    fn only_a_peeper_package_passes() {
        assert_eq!(check_identity(&id(UPGRADE_CODE, "Peeper")), Ok(()));
        let braced = format!("{{{}}}", UPGRADE_CODE.to_lowercase());
        assert_eq!(check_identity(&id(&braced, "Peeper")), Ok(()));
        assert_eq!(
            check_identity(&id("{00000000-0000-0000-0000-000000000000}", "Peeper")),
            Err(UpdateError::WrongPackage)
        );
        assert_eq!(
            check_identity(&id(UPGRADE_CODE, "Other")),
            Err(UpdateError::WrongPackage)
        );
    }

    struct Fake(Result<MsiIdentity, String>);

    impl MsiApi for Fake {
        fn identity(&self, _msi: &Path) -> Result<MsiIdentity, String> {
            self.0.clone()
        }

        fn registered_folder(&self) -> Option<PathBuf> {
            None
        }
    }

    #[test]
    fn an_unreadable_package_is_refused() {
        let p = Path::new("x.msi");
        assert_eq!(
            verify_package(&Fake(Err("bad".into())), p),
            Err(UpdateError::WrongPackage)
        );
        assert_eq!(verify_package(&NoMsi, p), Err(UpdateError::WrongPackage));
        assert_eq!(
            verify_package(&Fake(Ok(id(UPGRADE_CODE, "Peeper"))), p),
            Ok(())
        );
    }

    #[test]
    fn the_running_exe_folder_wins() {
        let exe = Path::new(r"D:\Apps\Peeper\peeper.exe");
        assert_eq!(
            install_folder(exe, None),
            (PathBuf::from(r"D:\Apps\Peeper"), false)
        );
        assert_eq!(
            install_folder(exe, Some(Path::new(r"d:\apps\peeper\"))),
            (PathBuf::from(r"D:\Apps\Peeper"), false)
        );
        assert_eq!(
            install_folder(exe, Some(Path::new(r"C:\Program Files\Peeper"))),
            (PathBuf::from(r"D:\Apps\Peeper"), true)
        );
    }
}
