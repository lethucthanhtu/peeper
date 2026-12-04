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
