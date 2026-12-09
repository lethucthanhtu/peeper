//! "Use this password for the other cameras too".
//!
//! An import adds every camera without a password and marks it `needs_secret`. Typing the same
//! password once for each of them is tedious, so the password section of the edit dialog can offer
//! to store the typed password for every other LAN camera that still waits for one.

use camdeck_core::ids::DeviceId;
use camdeck_core::secret::SecretStore;

use super::{FormError, change_secret, secret_changed_msgs};
use crate::state::{AppState, CameraView, Msg};

/// The other LAN cameras that still wait for a password, in list order.
pub(super) fn waiting<'a>(state: &'a AppState, current: &DeviceId) -> Vec<&'a CameraView> {
    state
        .cameras
        .iter()
        .filter(|c| c.provider.is_lan() && c.needs_secret && &c.id != current)
        .collect()
}

/// What [`apply`] did.
#[derive(Debug, Default)]
pub(super) struct Applied {
    /// How many cameras now have the password.
    pub saved: usize,
    /// Leave the "needs a password" state and retry, for each camera that got it.
    pub msgs: Vec<Msg>,
    /// The first store failure. The cameras before it keep the password.
    pub error: Option<FormError>,
}

/// Stores `password` for each of `targets`. Stops at the first store failure, so what was saved
/// before it is still reported. Nothing is stored for an empty password.
pub(super) fn apply(targets: &[&CameraView], password: &str, store: &dyn SecretStore) -> Applied {
    let mut done = Applied::default();
    for cam in targets {
        let mut buffer = password.to_owned();
        match change_secret(&cam.id, &mut buffer, store) {
            Ok(()) => {
                done.saved += 1;
                done.msgs.extend(secret_changed_msgs(cam));
            }
            Err(e) => {
                done.error = Some(e);
                break;
            }
        }
    }
    done
}

/// Stores the typed password for `original` and, with `others`, for those cameras too. The others
/// go first because [`change_secret`] clears the buffer. The password of `original` is saved even
/// when one of the others failed; the failure is reported in [`Applied::error`].
pub(super) fn save(
    original: &CameraView,
    others: &[&CameraView],
    buffer: &mut String,
    store: &dyn SecretStore,
) -> Applied {
    let mut done = apply(others, buffer, store);
    match change_secret(&original.id, buffer, store) {
        Ok(()) => {
            done.saved += 1;
            done.msgs.extend(secret_changed_msgs(original));
        }
        Err(e) => {
            done.error.get_or_insert(e);
        }
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;
    use camdeck_config::model::{Config, Layout};
    use camdeck_config::paths::DataDir;
    use camdeck_core::ids::{CredentialRef, PresetKey, ProviderId};
    use camdeck_core::secret::{InMemorySecretStore, SecretError, SecretString};
    use secrecy::ExposeSecret;

    fn lan(uuid: &str, needs_secret: bool) -> CameraView {
        CameraView {
            id: DeviceId::lan(uuid),
            name: uuid.to_owned(),
            provider: ProviderId::lan(),
            preset: PresetKey::from("generic"),
            host: "192.168.1.2".to_owned(),
            rtsp_port: 554,
            onvif_port: 80,
            username: None,
            main_path: None,
            sub_path: None,
            needs_secret,
        }
    }

    fn password_of(store: &InMemorySecretStore, uuid: &str) -> Option<String> {
        match store.get(&CredentialRef::lan(uuid)) {
            Ok(s) => Some(s.expose_secret().to_owned()),
            Err(SecretError::NotFound) => None,
            Err(e) => panic!("{e}"),
        }
    }

    #[test]
    fn only_other_lan_cameras_that_wait_for_a_password_are_offered() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let dir = DataDir::resolve(Some(tmp.path().as_os_str().to_owned()), tmp.path());
        let mut state = AppState::new(&dir, &Config::default(), Layout::default());
        state.cameras = vec![
            lan("a", true),
            lan("b", true),
            lan("c", false),
            lan("d", true),
        ];
        let ids: Vec<_> = waiting(&state, &DeviceId::lan("a"))
            .iter()
            .map(|c| c.id.as_str().to_owned())
            .collect();
        assert_eq!(ids, ["lan:b", "lan:d"]);
    }

    #[test]
    fn the_password_is_stored_for_every_target_and_each_is_retried() {
        let store = InMemorySecretStore::default();
        let (b, d) = (lan("b", true), lan("d", true));
        let done = apply(&[&b, &d], "fake-pass-1", &store);
        assert_eq!(done.saved, 2);
        assert!(done.error.is_none());
        assert_eq!(password_of(&store, "b").as_deref(), Some("fake-pass-1"));
        assert_eq!(password_of(&store, "d").as_deref(), Some("fake-pass-1"));
        let retried: Vec<_> = done
            .msgs
            .iter()
            .filter_map(|m| match m {
                Msg::Retry(id) => Some(id.as_str().to_owned()),
                _ => None,
            })
            .collect();
        assert_eq!(retried, ["lan:b", "lan:d"]);
        let left_lock = done
            .msgs
            .iter()
            .filter(|m| matches!(m, Msg::EditCamera(c) if !c.needs_secret))
            .count();
        assert_eq!(
            left_lock, 2,
            "each camera leaves the needs-a-password state"
        );
    }

    #[test]
    fn an_empty_password_stores_nothing() {
        let store = InMemorySecretStore::default();
        let b = lan("b", true);
        let done = apply(&[&b], "", &store);
        assert_eq!(done.saved, 0);
        assert_eq!(done.error, Some(FormError::EmptySecret));
        assert!(done.msgs.is_empty());
        assert_eq!(password_of(&store, "b"), None);
    }

    #[test]
    fn a_store_failure_stops_and_keeps_what_was_saved_before_it() {
        struct FailsOn(&'static str, InMemorySecretStore);
        impl SecretStore for FailsOn {
            fn get(&self, r: &CredentialRef) -> Result<SecretString, SecretError> {
                self.1.get(r)
            }
            fn set(&self, r: &CredentialRef, s: &SecretString) -> Result<(), SecretError> {
                if r.as_str().ends_with(self.0) {
                    return Err(SecretError::Unavailable("locked".into()));
                }
                self.1.set(r, s)
            }
            fn delete(&self, r: &CredentialRef) -> Result<(), SecretError> {
                self.1.delete(r)
            }
        }
        let store = FailsOn("c", InMemorySecretStore::default());
        let (b, c, d) = (lan("b", true), lan("c", true), lan("d", true));
        let done = apply(&[&b, &c, &d], "fake-pass-2", &store);
        assert_eq!(done.saved, 1);
        assert!(matches!(done.error, Some(FormError::Store(_))));
        assert!(
            store.get(&CredentialRef::lan("d")).is_err(),
            "stopped before d"
        );
    }

    #[test]
    fn save_stores_for_this_camera_and_the_others_and_clears_the_buffer() {
        let store = InMemorySecretStore::default();
        let (a, b) = (lan("a", true), lan("b", true));
        let mut buffer = String::from("fake-pass-3");
        let done = save(&a, &[&b], &mut buffer, &store);
        assert_eq!((done.saved, done.error), (2, None));
        assert!(buffer.is_empty());
        assert_eq!(password_of(&store, "a").as_deref(), Some("fake-pass-3"));
        assert_eq!(password_of(&store, "b").as_deref(), Some("fake-pass-3"));
    }

    #[test]
    fn save_without_others_touches_only_this_camera() {
        let store = InMemorySecretStore::default();
        let a = lan("a", true);
        let mut buffer = String::from("fake-pass-4");
        let done = save(&a, &[], &mut buffer, &store);
        assert_eq!(done.saved, 1);
        assert_eq!(password_of(&store, "a").as_deref(), Some("fake-pass-4"));
        assert_eq!(password_of(&store, "b"), None);
    }
}
