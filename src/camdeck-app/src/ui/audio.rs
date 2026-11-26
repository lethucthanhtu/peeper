//! UI: the speaker button and volume of one tile (ADR-0015).
//!
//! [`AudioState`](crate::state::AudioState) says which tile is unmuted; [`sync`] pushes that to
//! the tiles every frame, so a restarted tile picks it up, and mutes a tile that went hidden.
//! A tile whose stream carries no audio shows neither the button nor the volume; its More
//! menu shows only when the camera offers quick controls.

use eframe::egui;

use camdeck_core::ids::DeviceId;

use super::TileSource;
use super::icons::{self, Icon};
use super::theme::{self, radius, size};
use crate::i18n;
use crate::state::{AppState, Msg};

/// What the tile's audio output can do, from the tile.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TileAudio {
    /// The stream carries no audio (yet).
    #[default]
    None,
    Ready,
    /// The sound output failed to start or broke.
    Failed,
}

/// What the speaker button of a tile shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpeakerButton {
    /// No audio: no button.
    Hidden,
    Unmute,
    Mute,
    /// Unmuted but the output failed: a warning that mutes on click.
    Failed,
}

pub fn speaker_button(state: &AppState, id: &DeviceId, audio: TileAudio) -> SpeakerButton {
    match (audio, state.audio.plays(id)) {
        (TileAudio::None, _) => SpeakerButton::Hidden,
        (_, false) => SpeakerButton::Unmute,
        (TileAudio::Ready, true) => SpeakerButton::Mute,
        (TileAudio::Failed, true) => SpeakerButton::Failed,
    }
}

/// Tells every tile whether it plays and at what volume; `shown` says which tiles are on screen.
/// Returns [`Msg::StopAudio`] for the unmuted tile once it is hidden.
pub fn sync(
    state: &AppState,
    tiles: &dyn TileSource,
    shown: impl Fn(&DeviceId) -> bool,
) -> Vec<Msg> {
    let mut out = Vec::new();
    for cam in &state.cameras {
        let plays = state.audio.plays(&cam.id);
        let visible = shown(&cam.id);
        // Half-duplex (ADR-0017): a talking tile's own audio is muted, there is no AEC.
        let talking = state.talk.is_on(&cam.id);
        tiles.set_audio(
            &cam.id,
            plays && visible && !talking,
            state.audio.volume(&cam.id),
        );
        if plays && !visible {
            out.push(Msg::StopAudio(cam.id.clone()));
        }
    }
    out
}

/// Stable popup id for a tile's overflow ("More") menu.
pub fn more_popup_id(id: &DeviceId) -> egui::Id {
    egui::Id::unique(("camdeck.tile.more", id))
}

/// Detection, night-vision and defence mode settings offered by a tile's camera.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OfferedSettings {
    pub sensitivity: bool,
    pub human: bool,
    pub vehicle: bool,
    pub night_vision: Vec<camdeck_core::caps::NightVisionMode>,
    pub defence_mode: bool,
}

impl OfferedSettings {
    pub fn has_detection(&self) -> bool {
        self.sensitivity || self.human || self.vehicle || self.defence_mode
    }

    pub fn is_empty(&self) -> bool {
        !self.has_detection() && self.night_vision.is_empty()
    }
}

/// What the tile's More menu holds: volume (with audio), quick controls, and detection /
/// night-vision settings.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MoreMenu {
    pub audio: TileAudio,
    pub quick: Vec<camdeck_core::caps::QuickControl>,
    pub settings: OfferedSettings,
    /// The tile has a Device sheet (info, storage, restart).
    pub device: bool,
    /// The camera has a sub stream, so the live quality row applies.
    pub live_quality: bool,
}

impl MoreMenu {
    pub fn audio(audio: TileAudio) -> Self {
        MoreMenu {
            audio,
            quick: Vec::new(),
            settings: OfferedSettings::default(),
            device: false,
            live_quality: false,
        }
    }

    /// Whether the More button shows at all.
    pub fn shown(&self) -> bool {
        self.audio != TileAudio::None
            || !self.quick.is_empty()
            || !self.settings.is_empty()
            || self.device
            || self.live_quality
    }
}

/// The speaker button (with audio), then the overflow button holding the quick controls,
/// detection / night-vision settings, and volume slider (right to left). Opening the menu
/// reads the current control and setting values.
///
/// Returns `(msgs, more_menu_open)`. The caller keeps the tile hover bar visible while
/// `more_menu_open` is `true` so moving the pointer onto the popup never hides the bar or
/// destroys the popup.
pub fn show_sized(
    ui: &mut egui::Ui,
    state: &AppState,
    id: &DeviceId,
    menu: &MoreMenu,
    side: f32,
    was_open: bool,
) -> (Vec<Msg>, bool) {
    let mut out = Vec::new();
    if !menu.shown() {
        return (out, false);
    }
    let speaker = match speaker_button(state, id, menu.audio) {
        SpeakerButton::Hidden => None,
        SpeakerButton::Unmute => Some((Icon::SpeakerMuted, i18n::audio_unmute(), false)),
        SpeakerButton::Mute => Some((Icon::Speaker, i18n::audio_mute(), true)),
        SpeakerButton::Failed => Some((Icon::Warning, i18n::audio_failed(), true)),
    };
    if let Some((icon, tip, active)) = speaker
        && icons::button_on_dark(ui, icon, tip, true, active, side).clicked()
    {
        out.push(Msg::ToggleAudio(id.clone()));
    }
    let more = icons::button_on_dark(ui, Icon::More, i18n::tile_more(), true, was_open, side);
    let popup_id = more_popup_id(id);
    let max_h = super::modal::max_popup_height(ui.ctx().content_rect().height());
    egui::Popup::menu(&more)
        .id(popup_id)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.set_min_width(size::MENU_MIN_W);
            egui::ScrollArea::vertical()
                .id_salt(popup_id.with("scroll"))
                .max_height(max_h)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    if !menu.quick.is_empty() {
                        out.extend(super::quick::show(ui, state, id, &menu.quick));
                    }
                    if !menu.settings.is_empty() {
                        if !menu.quick.is_empty() {
                            ui.separator();
                        }
                        out.extend(super::quick::show_settings(ui, state, id, &menu.settings));
                    }
                    if menu.live_quality {
                        if !menu.quick.is_empty() || !menu.settings.is_empty() {
                            ui.separator();
                        }
                        out.extend(super::live_quality::show(ui, state, id));
                    }
                    if menu.audio != TileAudio::None {
                        if !menu.quick.is_empty() || !menu.settings.is_empty() || menu.live_quality
                        {
                            ui.separator();
                        }
                        let mut pct = (state.audio.volume(id) * 100.0).round();
                        let slider = ui.add(
                            egui::Slider::new(&mut pct, 0.0..=100.0)
                                .suffix("%")
                                .text(i18n::audio_volume()),
                        );
                        theme::paint_focus_ring(ui, &slider, radius::MD);
                        if slider.changed() {
                            out.push(Msg::SetVolume(id.clone(), pct / 100.0));
                        }
                    }
                    if menu.device {
                        let above = menu.audio != TileAudio::None
                            || !menu.quick.is_empty()
                            || !menu.settings.is_empty()
                            || menu.live_quality;
                        if above {
                            ui.separator();
                        }
                        let kind = theme::ButtonKind::Secondary;
                        let label = i18n::t(i18n::Key::DeviceSheet);
                        if theme::add_kind(ui, kind, theme::button(kind, label), true).clicked() {
                            out.push(Msg::Maint(crate::maintenance::MaintMsg::Open(id.clone())));
                            ui.close();
                        }
                    }
                });
        });
    let is_open = egui::Popup::is_id_open(ui.ctx(), popup_id);
    if is_open && !was_open {
        if !menu.quick.is_empty() {
            out.push(Msg::Quick(crate::quick::QuickMsg::Open(id.clone())));
        }
        if !menu.settings.is_empty() {
            out.push(Msg::CamSettings(crate::cam_settings::CamSettingsMsg::Open(
                id.clone(),
            )));
        }
    }
    (out, is_open)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::path::Path;

    use camdeck_config::model::{CameraConfig, Config, Layout};
    use camdeck_config::paths::DataDir;
    use camdeck_core::caps::Capabilities;
    use camdeck_core::frame::{DecodedFrame, TileSize};
    use camdeck_core::ids::{PresetKey, ProviderId};
    use camdeck_media::path::TileView;

    use super::*;
    use crate::state::update;

    fn state(ids: &[&DeviceId]) -> AppState {
        let dir = DataDir::resolve(Some(r"E:\unused".into()), Path::new(r"E:\unused"));
        let mut cfg = Config::default();
        for id in ids {
            cfg.camera.push(CameraConfig::new(
                (*id).clone(),
                "Front",
                ProviderId::lan(),
                PresetKey::new("generic"),
                "192.0.2.10",
            ));
        }
        AppState::new(&dir, &cfg, Layout::default())
    }

    /// Records the last `set_audio` per device.
    #[derive(Default)]
    struct Fake {
        set: RefCell<Vec<(DeviceId, bool, f32)>>,
    }

    impl TileSource for Fake {
        fn view(&self, _id: &DeviceId) -> Option<TileView> {
            None
        }
        fn take_frame(&self, _id: &DeviceId) -> Option<DecodedFrame> {
            None
        }
        fn set_visible(&self, _id: &DeviceId, _visible: bool) {}
        fn set_target(&self, _id: &DeviceId, _size: TileSize) {}
        fn capabilities(&self, _id: &DeviceId) -> Option<Capabilities> {
            None
        }
        fn set_audio(&self, id: &DeviceId, on: bool, volume: f32) {
            self.set.borrow_mut().push((id.clone(), on, volume));
        }
    }

    #[test]
    fn button_shows_only_for_tiles_with_audio() {
        let a = DeviceId::lan("a");
        let mut st = state(&[&a]);
        assert_eq!(
            speaker_button(&st, &a, TileAudio::None),
            SpeakerButton::Hidden
        );
        assert_eq!(
            speaker_button(&st, &a, TileAudio::Ready),
            SpeakerButton::Unmute
        );
        update(&mut st, Msg::ToggleAudio(a.clone()));
        assert_eq!(
            speaker_button(&st, &a, TileAudio::Ready),
            SpeakerButton::Mute
        );
        assert_eq!(
            speaker_button(&st, &a, TileAudio::Failed),
            SpeakerButton::Failed
        );
        assert_eq!(
            speaker_button(&st, &a, TileAudio::None),
            SpeakerButton::Hidden
        );
    }

    #[test]
    fn sync_enables_only_the_unmuted_visible_tile() {
        let a = DeviceId::lan("a");
        let b = DeviceId::lan("b");
        let mut st = state(&[&a, &b]);
        let tiles = Fake::default();

        // All muted: nothing is enabled.
        assert!(sync(&st, &tiles, |_| true).is_empty());
        assert!(tiles.set.borrow().iter().all(|(_, on, _)| !on));

        update(&mut st, Msg::ToggleAudio(b.clone()));
        update(&mut st, Msg::SetVolume(b.clone(), 0.5));
        tiles.set.borrow_mut().clear();
        assert!(sync(&st, &tiles, |_| true).is_empty());
        assert_eq!(
            *tiles.set.borrow(),
            vec![(a.clone(), false, 1.0), (b.clone(), true, 0.5)]
        );
    }

    #[test]
    fn a_hidden_unmuted_tile_stops_and_is_muted() {
        let a = DeviceId::lan("a");
        let mut st = state(&[&a]);
        let tiles = Fake::default();
        update(&mut st, Msg::ToggleAudio(a.clone()));

        let msgs = sync(&st, &tiles, |_| false);
        assert_eq!(tiles.set.borrow().as_slice(), &[(a.clone(), false, 1.0)]);
        assert!(matches!(msgs.as_slice(), [Msg::StopAudio(id)] if *id == a));
        for m in msgs {
            update(&mut st, m);
        }
        assert_eq!(st.audio.on, None);
    }

    #[test]
    fn a_talking_tile_is_muted_without_losing_its_audio_choice() {
        let a = DeviceId::lan("a");
        let mut st = state(&[&a]);
        let tiles = Fake::default();
        update(&mut st, Msg::ToggleAudio(a.clone()));
        update(&mut st, Msg::TalkHold(Some(a.clone())));

        assert!(sync(&st, &tiles, |_| true).is_empty(), "no StopAudio");
        assert_eq!(tiles.set.borrow().as_slice(), &[(a.clone(), false, 1.0)]);

        update(&mut st, Msg::TalkHold(None));
        tiles.set.borrow_mut().clear();
        sync(&st, &tiles, |_| true);
        assert_eq!(tiles.set.borrow().as_slice(), &[(a, true, 1.0)]);
    }

    #[test]
    fn the_more_menu_shows_with_audio_or_quick_controls() {
        assert!(!MoreMenu::audio(TileAudio::None).shown());
        assert!(MoreMenu::audio(TileAudio::Ready).shown());
        let quick = MoreMenu {
            audio: TileAudio::None,
            quick: vec![camdeck_core::caps::QuickControl::Privacy],
            settings: OfferedSettings::default(),
            device: false,
            live_quality: false,
        };
        assert!(quick.shown());
        let det = MoreMenu {
            audio: TileAudio::None,
            quick: Vec::new(),
            settings: OfferedSettings {
                sensitivity: true,
                ..OfferedSettings::default()
            },
            device: false,
            live_quality: false,
        };
        assert!(det.shown());
        let device = MoreMenu {
            device: true,
            ..MoreMenu::audio(TileAudio::None)
        };
        assert!(device.shown());
        let quality = MoreMenu {
            live_quality: true,
            ..MoreMenu::audio(TileAudio::None)
        };
        assert!(quality.shown());
    }

    #[test]
    fn more_menu_popup_scrolls_within_modal_height_budget() {
        let a = DeviceId::lan("a");
        let st = state(&[&a]);
        let menu = MoreMenu {
            audio: TileAudio::Ready,
            quick: camdeck_core::caps::QuickControl::ALL.to_vec(),
            settings: OfferedSettings {
                sensitivity: true,
                human: true,
                vehicle: true,
                night_vision: camdeck_core::caps::NightVisionMode::ALL.to_vec(),
                defence_mode: false,
            },
            device: true,
            live_quality: true,
        };
        let ctx = egui::Context::default();
        theme::install(&ctx);
        egui::Popup::open_id(&ctx, more_popup_id(&a));
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(640.0, 360.0),
            )),
            ..egui::RawInput::default()
        };
        let mut opened = false;
        theme::run_headless(&ctx, input, |ui| {
            let (_msgs, is_open) = show_sized(ui, &st, &a, &menu, 24.0, false);
            opened = is_open;
        });
        assert!(opened);
        assert!(super::super::modal::max_popup_height(360.0) < 360.0);
    }
}
