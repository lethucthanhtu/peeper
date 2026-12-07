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
use super::theme::{self, radius};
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
    match (audio, state.live_audio_plays(id)) {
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
        // Talk overrides the user's choice without changing it (ADR-0054, amends ADR-0017).
        tiles.set_audio(
            &cam.id,
            state.live_audio_plays(&cam.id) && visible,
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
    /// Local detection is on, so the per-camera Detection section applies (ADR-0025).
    pub detect: bool,
    /// The camera shows (and maybe lets Peeper edit) its detection area.
    pub area: Option<super::detection_area::AreaOffer>,
    /// The camera supports PTZ presets, so scheduled presets can be configured.
    pub preset_schedule: bool,
}

impl MoreMenu {
    pub fn audio(audio: TileAudio) -> Self {
        MoreMenu {
            audio,
            quick: Vec::new(),
            settings: OfferedSettings::default(),
            device: false,
            live_quality: false,
            detect: false,
            area: None,
            preset_schedule: false,
        }
    }

    /// Whether the More button shows at all.
    pub fn shown(&self) -> bool {
        self.audio != TileAudio::None
            || !self.quick.is_empty()
            || !self.settings.is_empty()
            || self.device
            || self.live_quality
            || self.detect
            || self.area.is_some()
            || self.preset_schedule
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
    super::menu::anchored(&more, popup_id, |ui| {
        // Text content (headings, switches, segmented controls, sliders) sits in by the
        // menu row inset so it lines up with the icon of the action rows below it.
        use super::menu::inset;
        // Sections in a fixed order, one separator between neighbours. A new entry (for
        // example a stream choice) is one more section here.
        let mut first = true;
        let mut next = |ui: &mut egui::Ui| {
            if !first {
                super::menu::separator(ui);
            }
            first = false;
        };
        // Live quality leads: it is the control people reach for most, and the settings
        // below can run past the scroll cap.
        if menu.live_quality {
            next(ui);
            out.extend(inset(ui, |ui| super::live_quality::show(ui, state, id)));
        }
        if !menu.quick.is_empty() {
            next(ui);
            out.extend(inset(ui, |ui| {
                super::quick::show(ui, state, id, &menu.quick)
            }));
        }
        if !menu.settings.is_empty() {
            next(ui);
            out.extend(inset(ui, |ui| {
                super::quick::show_settings(ui, state, id, &menu.settings)
            }));
        }
        if menu.detect {
            next(ui);
            out.extend(inset(ui, |ui| {
                super::detect_overlay::menu_section(ui, state, id)
            }));
        }
        if menu.audio != TileAudio::None {
            next(ui);
            inset(ui, |ui| {
                super::menu::heading(ui, i18n::audio_volume());
                let mut pct = (state.audio.volume(id) * 100.0).round();
                // The slider fills the row; the "%" value sits in its own box on the right.
                ui.spacing_mut().slider_width = (ui.available_width() - 56.0).max(48.0);
                let slider = ui
                    .add(egui::Slider::new(&mut pct, 0.0..=100.0).suffix("%"))
                    .on_hover_text(i18n::audio_volume());
                theme::paint_focus_ring(ui, &slider, radius::MD);
                if slider.changed() {
                    out.push(Msg::SetVolume(id.clone(), pct / 100.0));
                }
            });
        }
        if let Some(offer) = menu.area {
            next(ui);
            out.extend(super::detection_area::menu_section(ui, state, id, offer));
        }
        if menu.preset_schedule {
            next(ui);
            let label = i18n::t(i18n::Key::PresetScheduleTitle);
            if super::menu::action(ui, Icon::Calendar, label).clicked() {
                out.push(Msg::OpenPresetSchedule(id.clone()));
                ui.close();
            }
        }
        if menu.device {
            next(ui);
            let label = i18n::t(i18n::Key::DeviceSheet);
            if super::menu::action(ui, Icon::Camera, label).clicked() {
                out.push(Msg::Maint(crate::maintenance::MaintMsg::Open(id.clone())));
                ui.close();
            }
        }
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

    /// The last `set_audio` per device after one `sync` with every tile shown.
    fn synced(st: &AppState) -> Vec<(DeviceId, bool, f32)> {
        let tiles = Fake::default();
        sync(st, &tiles, |_| true);
        tiles.set.into_inner()
    }

    /// Holds talk on `id` and reports talk `seq` as talking.
    fn talk(st: &mut AppState, id: &DeviceId, seq: u64) {
        update(st, Msg::TalkHold(Some(id.clone())));
        update(
            st,
            Msg::TalkUpdate(id.clone(), seq, crate::talk::TalkUpdate::Talking),
        );
    }

    #[test]
    fn talk_unmutes_the_talking_tile_at_its_own_volume() {
        // Full duplex (ADR-0054): a muted tile plays while it talks, and the user's mute
        // choice itself is untouched.
        let a = DeviceId::lan("a");
        let mut st = state(&[&a]);
        update(&mut st, Msg::SetVolume(a.clone(), 0.4));
        talk(&mut st, &a, 1);

        assert_eq!(synced(&st), vec![(a.clone(), true, 0.4)]);
        assert_eq!(
            speaker_button(&st, &a, TileAudio::Ready),
            SpeakerButton::Mute
        );
        assert_eq!(st.audio.on, None, "the saved mute choice is kept");
    }

    #[test]
    fn a_connecting_talk_keeps_the_audio_choice_until_it_talks() {
        // No blip: a talk that fails while connecting never touched the audio.
        use crate::talk::{TalkFailure, TalkUpdate};
        let (a, b) = (DeviceId::lan("a"), DeviceId::lan("b"));
        let mut st = state(&[&a, &b]);
        update(&mut st, Msg::ToggleAudio(a.clone()));
        update(&mut st, Msg::TalkHold(Some(b.clone())));
        assert_eq!(
            synced(&st),
            vec![(a.clone(), true, 1.0), (b.clone(), false, 1.0)]
        );
        update(
            &mut st,
            Msg::TalkUpdate(b.clone(), 1, TalkUpdate::Failed(TalkFailure::Reset)),
        );
        assert_eq!(synced(&st), vec![(a, true, 1.0), (b, false, 1.0)]);
    }

    #[test]
    fn talk_mutes_the_other_tile_and_every_end_path_restores_it() {
        use crate::talk::{TalkFailure, TalkUpdate};
        let (a, b) = (DeviceId::lan("a"), DeviceId::lan("b"));
        let start = |end: &dyn Fn(&mut AppState)| {
            let mut st = state(&[&a, &b]);
            update(&mut st, Msg::ToggleAudio(a.clone()));
            update(&mut st, Msg::SetVolume(a.clone(), 0.3));
            update(&mut st, Msg::SetVolume(b.clone(), 0.7));
            talk(&mut st, &b, 1);
            assert_eq!(
                synced(&st),
                vec![(a.clone(), false, 0.3), (b.clone(), true, 0.7)],
                "one output at a time: the talking tile"
            );
            end(&mut st);
            st
        };
        let before = vec![(a.clone(), true, 0.3), (b.clone(), false, 0.7)];
        type End<'a> = (&'a str, &'a dyn Fn(&mut AppState));
        let ends: [End; 4] = [
            ("stop", &|st| {
                update(st, Msg::TalkHold(None));
            }),
            ("ended", &|st| {
                update(st, Msg::TalkUpdate(b.clone(), 1, TalkUpdate::Ended));
            }),
            ("error", &|st| {
                update(
                    st,
                    Msg::TalkUpdate(b.clone(), 1, TalkUpdate::Failed(TalkFailure::MicMissing)),
                );
            }),
            ("camera switch to the unmuted tile ends on b", &|st| {
                update(st, Msg::TalkHold(None));
                talk(st, &a, 2);
                assert_eq!(
                    synced(st),
                    vec![(a.clone(), true, 0.3), (b.clone(), false, 0.7)]
                );
                update(st, Msg::TalkHold(None));
            }),
        ];
        for (name, end) in ends {
            let st = start(end);
            assert_eq!(synced(&st), before, "{name}");
            assert!(st.audio.plays(&a) && !st.audio.plays(&b), "{name}");
        }

        // Switching talk straight from b to a.
        let st = start(&|st| {
            talk(st, &a, 2);
        });
        assert_eq!(
            synced(&st),
            vec![(a.clone(), true, 0.3), (b.clone(), false, 0.7)]
        );

        // Closing the talking tile.
        let st = start(&|st| {
            update(st, Msg::RemoveCamera(b.clone()));
        });
        assert_eq!(synced(&st), vec![(a.clone(), true, 0.3)]);
    }

    #[test]
    fn muting_during_talk_lasts_only_for_that_talk() {
        let a = DeviceId::lan("a");
        let mut st = state(&[&a]);
        talk(&mut st, &a, 1);
        update(&mut st, Msg::ToggleAudio(a.clone()));
        assert_eq!(synced(&st), vec![(a.clone(), false, 1.0)]);
        assert_eq!(
            speaker_button(&st, &a, TileAudio::Ready),
            SpeakerButton::Unmute
        );
        update(&mut st, Msg::ToggleAudio(a.clone()));
        assert_eq!(synced(&st), vec![(a.clone(), true, 1.0)]);
        update(&mut st, Msg::ToggleAudio(a.clone()));

        update(&mut st, Msg::TalkHold(None));
        assert_eq!(st.audio.on, None, "the saved choice is still muted");
        assert_eq!(synced(&st), vec![(a.clone(), false, 1.0)]);
        talk(&mut st, &a, 2);
        assert_eq!(
            synced(&st),
            vec![(a, true, 1.0)],
            "the next talk unmutes again"
        );
    }

    #[test]
    fn a_click_on_another_tile_during_a_full_duplex_talk_changes_nothing() {
        // The other tile shows Unmute (silenced by the talk); a click must not flip the
        // saved choice out of sight, whichever way it was.
        let (a, b, c) = (DeviceId::lan("a"), DeviceId::lan("b"), DeviceId::lan("c"));
        let mut st = state(&[&a, &b, &c]);
        update(&mut st, Msg::ToggleAudio(a.clone()));
        talk(&mut st, &b, 1);
        assert_eq!(
            speaker_button(&st, &a, TileAudio::Ready),
            SpeakerButton::Unmute
        );
        update(&mut st, Msg::ToggleAudio(a.clone()));
        update(&mut st, Msg::ToggleAudio(c.clone()));
        assert_eq!(
            synced(&st),
            vec![
                (a.clone(), false, 1.0),
                (b.clone(), true, 1.0),
                (c.clone(), false, 1.0)
            ]
        );

        update(&mut st, Msg::TalkHold(None));
        assert_eq!(st.audio.on, Some(a.clone()), "a's choice is kept");
        assert_eq!(
            synced(&st),
            vec![
                (a.clone(), true, 1.0),
                (b.clone(), false, 1.0),
                (c, false, 1.0)
            ]
        );

        // b was muted by choice: clicking b during a talk on a leaves it muted afterwards.
        update(&mut st, Msg::ToggleAudio(a.clone()));
        talk(&mut st, &a, 2);
        update(&mut st, Msg::ToggleAudio(b.clone()));
        update(&mut st, Msg::TalkHold(None));
        assert_eq!(st.audio.on, None);
        assert_eq!(synced(&st)[1], (b, false, 1.0));
    }

    #[test]
    fn a_click_on_the_half_duplex_talker_keeps_its_saved_choice() {
        let (a, b) = (DeviceId::lan("a"), DeviceId::lan("b"));
        let mut st = state(&[&a, &b]);
        update(&mut st, Msg::SetMuteLiveWhileTalking(true));
        update(&mut st, Msg::ToggleAudio(a.clone()));
        update(&mut st, Msg::TalkHold(Some(a.clone())));
        assert_eq!(
            speaker_button(&st, &a, TileAudio::Ready),
            SpeakerButton::Unmute
        );
        update(&mut st, Msg::ToggleAudio(a.clone()));
        assert_eq!(
            st.audio.on,
            Some(a.clone()),
            "the hidden choice did not flip"
        );
        assert_eq!(synced(&st)[0], (a.clone(), false, 1.0));

        // A visible tile still toggles: b plays now, and a stays muted after the talk.
        update(&mut st, Msg::ToggleAudio(b.clone()));
        assert_eq!(
            synced(&st),
            vec![(a.clone(), false, 1.0), (b.clone(), true, 1.0)]
        );
        update(&mut st, Msg::TalkHold(None));
        assert_eq!(synced(&st), vec![(a, false, 1.0), (b, true, 1.0)]);
    }

    #[test]
    fn with_mute_while_talking_on_a_talking_tile_is_muted_without_losing_its_audio_choice() {
        let (a, b) = (DeviceId::lan("a"), DeviceId::lan("b"));
        let mut st = state(&[&a, &b]);
        update(&mut st, Msg::SetMuteLiveWhileTalking(true));
        update(&mut st, Msg::ToggleAudio(a.clone()));
        update(&mut st, Msg::TalkHold(Some(a.clone())));

        let tiles = Fake::default();
        assert!(sync(&st, &tiles, |_| true).is_empty(), "no StopAudio");
        assert_eq!(
            tiles.set.into_inner(),
            vec![(a.clone(), false, 1.0), (b.clone(), false, 1.0)]
        );

        // Talking on b leaves the unmuted tile a playing (the old half-duplex rule).
        update(&mut st, Msg::TalkHold(Some(b.clone())));
        assert_eq!(
            synced(&st),
            vec![(a.clone(), true, 1.0), (b.clone(), false, 1.0)]
        );

        update(&mut st, Msg::TalkHold(None));
        assert_eq!(synced(&st), vec![(a, true, 1.0), (b, false, 1.0)]);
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
            detect: false,
            area: None,
            preset_schedule: false,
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
            detect: false,
            area: None,
            preset_schedule: false,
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
        let detect = MoreMenu {
            detect: true,
            ..MoreMenu::audio(TileAudio::None)
        };
        assert!(detect.shown());
        let area = MoreMenu {
            area: Some(super::super::detection_area::AreaOffer::ReadOnly),
            ..MoreMenu::audio(TileAudio::None)
        };
        assert!(area.shown());
        let sched = MoreMenu {
            preset_schedule: true,
            ..MoreMenu::audio(TileAudio::None)
        };
        assert!(sched.shown());
    }

    fn full_menu() -> MoreMenu {
        MoreMenu {
            audio: TileAudio::Ready,
            quick: camdeck_core::caps::QuickControl::ALL.to_vec(),
            settings: OfferedSettings {
                sensitivity: true,
                human: true,
                vehicle: true,
                night_vision: camdeck_core::caps::NightVisionMode::ALL.to_vec(),
                defence_mode: true,
            },
            device: true,
            live_quality: true,
            detect: true,
            area: Some(super::super::detection_area::AreaOffer::Editable),
            preset_schedule: true,
        }
    }

    /// Opens the More popup with its button at `button_right_top` (right edge, top edge) in a
    /// `screen` sized window (in physical pixels, scaled by `ppp` like the app's zoom) and returns the popup rect of every frame after the first.
    fn popup_rects(
        menu: &MoreMenu,
        screen: egui::Vec2,
        ppp: f32,
        button_right_top: egui::Pos2,
    ) -> Vec<egui::Rect> {
        let a = DeviceId::lan("a");
        let st = state(&[&a]);
        let ctx = egui::Context::default();
        theme::install(&ctx);
        ctx.set_pixels_per_point(ppp);
        egui::Popup::open_id(&ctx, more_popup_id(&a));
        let mut rects = Vec::new();
        for frame in 0..6 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, screen / ppp)),
                ..egui::RawInput::default()
            };
            theme::run_headless(&ctx, input, |ui| {
                let strip = egui::Rect::from_min_size(
                    egui::pos2(button_right_top.x - 250.0, button_right_top.y),
                    egui::vec2(250.0, 30.0),
                );
                let mut bar = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(strip)
                        .layout(egui::Layout::right_to_left(egui::Align::Center)),
                );
                let _ = show_sized(&mut bar, &st, &a, menu, 26.0, frame > 0);
            });
            if frame > 0 {
                let r = ctx.memory(|m| m.area_rect(more_popup_id(&a)));
                rects.push(r.expect("the popup is open and measured"));
            }
        }
        rects
    }

    #[test]
    fn more_menu_popup_fits_the_window_and_is_stable() {
        let menu = full_menu();
        for (w, h) in [(640.0, 360.0), (960.0, 540.0), (1920.0, 1080.0)] {
            for ppp in [1.0, 1.5, 2.0] {
                for at in [
                    egui::pos2(w / ppp - 8.0, 8.0),
                    egui::pos2(300.0, 8.0),
                    egui::pos2(w / ppp - 8.0, h / ppp - 40.0),
                ] {
                    let rects = popup_rects(&menu, egui::vec2(w, h), ppp, at);
                    let screen =
                        egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, h) / ppp);
                    let last = *rects.last().unwrap();
                    let ctxt = format!("screen {w}x{h} ppp {ppp} button {at:?} popup {last:?}");
                    for r in &rects {
                        assert!(
                            screen.expand(0.5).contains_rect(*r),
                            "popup leaves the window ({r:?}): {ctxt}"
                        );
                    }
                    assert!(
                        last.width() <= 290.0,
                        "popup is wider than its content needs: {ctxt}"
                    );
                    let prev = rects[rects.len() - 2];
                    assert!(
                        (prev.width() - last.width()).abs() < 1.5
                            && (prev.min - last.min).length() < 1.5,
                        "popup has not settled {prev:?} -> {last:?}: {ctxt}"
                    );
                }
            }
        }
    }
}
