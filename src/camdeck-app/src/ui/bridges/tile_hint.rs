//! The card of a cloud camera whose account is not signed in on this device: it names the
//! account to sign in to, where it would only say "Camera offline".

use camdeck_core::ids::DeviceId;
use camdeck_media::path::TileView;

use crate::i18n::{self, Key};
use crate::record_sync::status::{self, Facts, ItemStatus, SignInWhy};
use crate::state::AppState;

/// The card title of camera `id` showing `view`, when that card would say "Camera offline"
/// and the camera's cloud account needs a sign-in on this device.
pub fn sign_in(state: &AppState, id: &DeviceId, view: Option<&TileView>) -> Option<String> {
    let offline = view.is_some_and(|v| i18n::tile_text(v) == i18n::t(Key::TileReasonOffline));
    // Privacy and restarting cards cover the stream card.
    let covered = state.quick.privacy_on(id) || state.maint.restarting(id);
    if !offline || covered || id.bridge_parts().is_none() {
        return None;
    }
    let cfg = status::config_of(state).ok()?;
    let cam = cfg.camera.iter().find(|c| &c.id == id)?;
    match status::camera_status(&Facts::of(state, &cfg), cam) {
        // Only a sign-in missing here keeps the camera closed; an unsynced one still plays.
        ItemStatus::NeedsSignIn {
            label,
            why: SignInWhy::NotHere,
            ..
        } => Some(i18n::sync_round::status::open_camera(&label)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use camdeck_config::model::{AccountMeta, BridgeConfig, CameraConfig, Config, Layout};
    use camdeck_config::paths::DataDir;
    use camdeck_core::caps::StreamId;
    use camdeck_core::ids::{PresetKey, ProviderId};
    use camdeck_media::session::{Hint, StateKind};

    use super::*;
    use crate::i18n::Lang;
    use crate::record_sync::bridge_login_store::UnsyncedSignIn;
    use crate::record_sync::status::Inventory;

    const CLOUD: &str = "bridge:ezviz:C1";

    fn view(state: StateKind, hint: Option<Hint>) -> TileView {
        TileView {
            state,
            path: None,
            decoder: None,
            hint,
            stream: StreamId::Main,
            retry: None,
        }
    }

    /// A cloud camera of EZVIZ account "Home", which `signed_in` says has a sign-in here.
    fn state(signed_in: bool) -> AppState {
        let cam = CameraConfig::new(
            DeviceId::new(CLOUD),
            "Cam",
            ProviderId::new("bridge:ezviz"),
            PresetKey::from("generic"),
            "",
        );
        let cfg = Config {
            camera: vec![cam],
            ..Config::default()
        };
        let dir = DataDir::resolve(
            Some("E:\\test-camdeck".into()),
            Path::new("E:\\test-camdeck"),
        );
        let mut st = AppState::new(&dir, &cfg, Layout::default());
        let refs = if signed_in {
            vec!["ref".to_owned()]
        } else {
            Vec::new()
        };
        let account = AccountMeta {
            account_id: "a1".into(),
            display_name: Some("Home".into()),
            credential_refs: refs,
        };
        let bridge = BridgeConfig {
            enabled: true,
            accounts: vec![account],
        };
        st.sync_inventory = Some(Inventory {
            bridges: [("ezviz".to_owned(), bridge)].into(),
            ..Inventory::default()
        });
        st
    }

    #[test]
    fn an_offline_cloud_camera_of_an_account_not_signed_in_here_names_the_account() {
        i18n::set_lang(Lang::En);
        let id = DeviceId::new(CLOUD);
        let offline = view(StateKind::Closed, Some(Hint::DeviceOffline));
        let want = "Sign in to Home to open this camera";
        assert_eq!(
            sign_in(&state(false), &id, Some(&offline)).as_deref(),
            Some(want)
        );
        let by_state = view(StateKind::DeviceOffline, None);
        assert_eq!(
            sign_in(&state(false), &id, Some(&by_state)).as_deref(),
            Some(want)
        );
    }

    #[test]
    fn other_cards_and_signed_in_accounts_keep_their_text() {
        i18n::set_lang(Lang::En);
        let id = DeviceId::new(CLOUD);
        let offline = view(StateKind::Closed, Some(Hint::DeviceOffline));
        assert_eq!(
            sign_in(&state(true), &id, Some(&offline)),
            None,
            "signed in"
        );
        let mut unsynced = state(true);
        unsynced.settings.sync_passwords = true;
        unsynced.unsynced_sign_ins = vec![UnsyncedSignIn {
            bridge: "ezviz".into(),
            account_id: "a1".into(),
            label: "Home".into(),
        }];
        let got = sign_in(&unsynced, &id, Some(&offline));
        assert_eq!(got, None, "signed in, not synced");
        let opening = view(StateKind::Opening, None);
        assert_eq!(
            sign_in(&state(false), &id, Some(&opening)),
            None,
            "not offline"
        );
        assert_eq!(sign_in(&state(false), &id, None), None, "no stream");
        let mut unchecked = state(false);
        unchecked.sync_inventory = None;
        assert_eq!(
            sign_in(&unchecked, &id, Some(&offline)),
            None,
            "not checked yet"
        );
    }
}
