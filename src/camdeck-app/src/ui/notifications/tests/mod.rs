//! Tests for the notification centre, by topic. This file holds the fakes and builders they share.

use super::*;

mod filters;
mod lightbox;
mod opening;
mod previews;
mod save;

pub(super) fn view(kind: EventKind) -> AlarmView {
    AlarmView {
        id: AlarmId::new("a"),
        device_id: DeviceId::new("ezviz:cam"),
        camera_name: "Gate".into(),
        kind,
        at: UNIX_EPOCH,
        has_picture: false,
        read: false,
        detail: None,
    }
}

/// A tile source with no video: it knows the cloud serials in `serials` and, with `playback`,
/// says every camera can play back its SD card.
#[derive(Default)]
pub(super) struct FakeTiles {
    serials: Vec<(DeviceId, &'static str)>,
    playback: bool,
}

impl FakeTiles {
    fn serials(serials: Vec<(DeviceId, &'static str)>) -> Self {
        Self {
            serials,
            playback: false,
        }
    }

    fn playback() -> Self {
        Self {
            serials: Vec::new(),
            playback: true,
        }
    }
}

impl TileSource for FakeTiles {
    fn view(&self, _id: &DeviceId) -> Option<camdeck_media::path::TileView> {
        None
    }
    fn take_frame(&self, _id: &DeviceId) -> Option<camdeck_core::frame::DecodedFrame> {
        None
    }
    fn set_visible(&self, _id: &DeviceId, _visible: bool) {}
    fn set_target(&self, _id: &DeviceId, _size: camdeck_core::frame::TileSize) {}
    fn capabilities(&self, _id: &DeviceId) -> Option<camdeck_core::caps::Capabilities> {
        self.playback.then(|| camdeck_core::caps::Capabilities {
            playback: Some(camdeck_core::caps::PlaybackCaps {
                sd: true,
                cloud: false,
                sd_card: None,
            }),
            ..camdeck_core::caps::Capabilities::default()
        })
    }
    fn serial(&self, id: &DeviceId) -> Option<String> {
        self.serials
            .iter()
            .find(|(d, _)| d == id)
            .map(|(_, s)| (*s).to_owned())
    }
}

fn camera(id: &str, name: &str, lan: bool) -> crate::state::CameraView {
    crate::state::CameraView {
        id: DeviceId::new(id),
        name: name.into(),
        provider: if lan {
            camdeck_core::ids::ProviderId::lan()
        } else {
            camdeck_core::ids::ProviderId::bridge("ezviz")
        },
        preset: camdeck_core::ids::PresetKey::from("ezviz-h8c"),
        host: String::new(),
        rtsp_port: 554,
        onvif_port: 80,
        username: None,
        main_path: None,
        sub_path: None,
        needs_secret: false,
    }
}

fn linked_state() -> (AppState, FakeTiles, tempfile::TempDir) {
    use camdeck_config::model::{Config, Layout as GridLayout};
    use camdeck_config::paths::DataDir;
    let home = tempfile::tempdir().expect("tempdir");
    let data_dir = DataDir::resolve(Some(home.path().join("data").into()), home.path());
    let mut state = AppState::new(&data_dir, &Config::default(), GridLayout::default());
    state.cameras.push(camera("lan:aaaa", "Gate", true));
    state
        .cameras
        .push(camera("bridge:ezviz:F1234567", "Gate (cloud)", false));
    state
        .cameras
        .push(camera("bridge:ezviz:G7654321", "Garage", false));
    let tiles = FakeTiles::serials(vec![
        (DeviceId::new("lan:aaaa"), "F1234567"),
        (DeviceId::new("bridge:ezviz:F1234567"), "F1234567"),
        (DeviceId::new("bridge:ezviz:G7654321"), "G7654321"),
    ]);
    for (i, dev) in [
        "bridge:ezviz:F1234567",
        "bridge:ezviz:G7654321",
        "bridge:ezviz:F1234567",
    ]
    .iter()
    .enumerate()
    {
        let mut a = view(EventKind::Motion);
        a.id = AlarmId::new(format!("a{i}"));
        a.device_id = DeviceId::new(*dev);
        state.notifications.alarms.push(a);
    }
    (state, tiles, home)
}

fn picture_alarm(id: &str) -> AlarmView {
    let mut a = view(EventKind::Motion);
    a.id = AlarmId::new(id);
    a.has_picture = true;
    a
}

fn one_pixel() -> crate::state::ThumbPixels {
    crate::state::ThumbPixels {
        size: [1, 1],
        rgba: std::sync::Arc::from(vec![9u8, 8, 7, 255]),
    }
}

pub(super) fn empty_state() -> (AppState, tempfile::TempDir) {
    use camdeck_config::model::{Config, Layout as GridLayout};
    use camdeck_config::paths::DataDir;
    let home = tempfile::tempdir().expect("tempdir");
    let data_dir = DataDir::resolve(Some(home.path().join("data").into()), home.path());
    (
        AppState::new(&data_dir, &Config::default(), GridLayout::default()),
        home,
    )
}
