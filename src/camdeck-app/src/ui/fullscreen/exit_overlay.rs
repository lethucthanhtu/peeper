//! The corner buttons of the fullscreen view: "Exit full screen" and, for a camera that can
//! pan and tilt, "PTZ controls" (UX-29).
//!
//! They sit in the top-right corner, on their own glass pill. They show for [`SHOW_SECS`] after
//! the fullscreen view opens and after any pointer or key input, longer than the bars, so the
//! way out is still there when the bars have gone. They stay while the pointer or the keyboard
//! focus is on them, and stay for good when motion is reduced. Hidden, nothing is drawn, so
//! there is no click target or Tab stop to trip over; the first key press brings them back.

use eframe::egui::{self, Align, Layout, Rect};

use super::{Icon, icons, tool_on_fill};
use crate::i18n::{self, Key};
use crate::state::Msg;
use crate::ui::theme::{color, radius, size, space};

/// The corner buttons show this long after the last input, in seconds.
pub const SHOW_SECS: f64 = 5.0;
// The buttons must outlast the bars, or the way out would go first.
const _: () = assert!(SHOW_SECS > super::HIDE_AFTER_SECS);

/// Side of a button: the smallest click area (owner decision D4).
pub const BUTTON: f32 = size::MIN_HIT;
/// Gap between the buttons.
const GAP: f32 = space::XS;
/// Padding between the pill and the buttons.
const PAD: f32 = space::XS;

/// How many buttons the pill holds.
fn count(ptz: bool) -> f32 {
    if ptz { 2.0 } else { 1.0 }
}

/// The pill's rect: at the right end of the top bar, centred in it.
pub fn rect(top: Rect, ptz: bool) -> Rect {
    let n = count(ptz);
    let w = n * BUTTON + (n - 1.0) * GAP + 2.0 * PAD;
    let h = BUTTON + 2.0 * PAD;
    let right = top.max.x - space::MD;
    Rect::from_min_size(
        egui::pos2(right - w, top.center().y - h / 2.0),
        egui::vec2(w, h),
    )
}

/// Whether the buttons show: input was less than [`SHOW_SECS`] ago, the pointer or the focus
/// is on them (`pinned`), or motion is reduced and nothing may fade away.
pub fn shown(last_activity: f64, now: f64, pinned: bool, reduced: bool) -> bool {
    pinned || reduced || now - last_activity < SHOW_SECS
}

/// Seconds until the buttons hide, for one repaint at that moment. `None` when they stay, so
/// nothing ticks while they are pinned, reduced or already gone.
pub fn repaint_in(last_activity: f64, now: f64, pinned: bool, reduced: bool) -> Option<f64> {
    let left = last_activity + SHOW_SECS - now;
    (!pinned && !reduced && left > 0.0).then_some(left)
}

/// Draws the pill in `pill` (from [`rect`]) at `opacity` and returns what was pressed.
/// `tile_id` is the id of the camera tile's click area: the PTZ button moves the keyboard focus
/// there, which shows the tile's PTZ controls (pad, zoom, presets) and makes them reachable by
/// keyboard.
pub fn show(
    ui: &mut egui::Ui,
    pill: Rect,
    slot: usize,
    tile_id: egui::Id,
    ptz: bool,
    opacity: f32,
) -> Vec<Msg> {
    let mut msgs = Vec::new();
    let glass = color::FULLSCREEN_GLASS.gamma_multiply(opacity);
    ui.painter()
        .rect_filled(pill, egui::CornerRadius::same(radius::PILL), glass);
    let ptz_open = ui.ctx().memory(|m| m.has_focus(tile_id));
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(pill.shrink(PAD))
            .layout(Layout::left_to_right(Align::Center)),
        |ui| {
            ui.set_opacity(opacity);
            ui.spacing_mut().item_spacing.x = GAP;
            let fill = tool_on_fill(super::Tool::Snapshot);
            if ptz {
                let tip = i18n::t(Key::FsPtz);
                if icons::round_on_dark(ui, Icon::Tracking, tip, true, ptz_open, fill, BUTTON)
                    .clicked()
                {
                    ui.ctx().memory_mut(|m| m.request_focus(tile_id));
                }
            }
            let tip = i18n::t(Key::FsExit);
            if icons::round_on_dark(ui, Icon::ExitFullscreen, tip, true, false, fill, BUTTON)
                .clicked()
            {
                msgs.push(Msg::ToggleFullscreen(slot));
            }
        },
    );
    msgs
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use camdeck_core::ids::DeviceId;

    use super::super::{FullscreenMemory, ToolInfo, TopInfo, parts, show as show_bars};
    use super::*;
    use crate::state::AppState;
    use crate::ui::audio::SpeakerButton;
    use crate::ui::motion;
    use crate::ui::theme;
    use crate::ui::tile::TileState;

    /// The slot the rig shows full screen.
    const SLOT: usize = 1;

    /// What one frame of the rig showed.
    struct Seen {
        msgs: Vec<Msg>,
        /// Each labelled node's bounds.
        nodes: Vec<(String, Rect)>,
        /// The label of the node with the keyboard focus.
        focus: Option<String>,
        /// The camera tile's click area has the keyboard focus.
        tile_focused: bool,
        repaint_delay: Duration,
    }

    impl Seen {
        fn node(&self, label: &str) -> Option<Rect> {
            self.nodes.iter().find(|(l, _)| l == label).map(|(_, r)| *r)
        }
    }

    /// The fullscreen bars over a camera tile, drawn frame by frame like the grid does.
    struct Rig {
        ctx: egui::Context,
        mem: FullscreenMemory,
        state: AppState,
        id: DeviceId,
        ptz: bool,
    }

    impl Rig {
        fn new(ptz: bool) -> Self {
            let id = DeviceId::lan("cam-1");
            let ctx = egui::Context::default();
            theme::install(&ctx);
            ctx.enable_accesskit();
            Self {
                ctx,
                mem: FullscreenMemory::default(),
                state: crate::ui::shell::tests::state_with(&[(&id, "Gate")], false),
                id,
                ptz,
            }
        }

        fn frame(&mut self, time: f64, events: Vec<egui::Event>) -> Seen {
            let area = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1280.0, 720.0));
            let p = parts(area);
            let input = egui::RawInput {
                screen_rect: Some(area),
                time: Some(time),
                events,
                ..Default::default()
            };
            let Self {
                ctx,
                mem,
                state,
                id,
                ptz,
            } = self;
            let (mut msgs, mut tile_focused) = (Vec::new(), false);
            let mut out = ctx.run_ui(input, |ui| {
                // The grid's click area of the tile, under the bars.
                let tile_id = ui.scope_id().with(("camdeck.tile", SLOT));
                ui.interact(p.tile, tile_id, egui::Sense::click_and_drag());
                mem.track(Some(SLOT), time);
                mem.ptz = *ptz;
                let top = TopInfo {
                    slot: SLOT,
                    name: "Gate",
                    state: TileState::Live,
                    resolution: None,
                    recording: None,
                };
                let tool = ToolInfo {
                    id,
                    can_talk: false,
                    speaker: SpeakerButton::Hidden,
                    presets: false,
                };
                msgs.extend(show_bars(ui, state, p, &top, &tool, &[], mem));
                tile_focused = ui.ctx().memory(|m| m.has_focus(tile_id));
            });
            out.textures_delta.clear();
            let repaint_delay = out.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
            let update = out.platform_output.accesskit_update;
            let label_of = |n: &egui::accesskit::Node| n.label().map(str::to_owned);
            let nodes = update
                .iter()
                .flat_map(|u| u.nodes.iter())
                .filter_map(|(_, n)| {
                    let b = n.bounds()?;
                    let r = Rect::from_min_max(
                        egui::pos2(b.x0 as f32, b.y0 as f32),
                        egui::pos2(b.x1 as f32, b.y1 as f32),
                    );
                    Some((label_of(n)?, r))
                })
                .collect();
            let focus = update.as_ref().and_then(|u| {
                let at = u.focus;
                u.nodes
                    .iter()
                    .find(|(id, _)| *id == at)
                    .and_then(|(_, n)| label_of(n))
            });
            Seen {
                msgs,
                nodes,
                focus,
                tile_focused,
                repaint_delay,
            }
        }

        /// A primary-button click at `at`, over three frames from `time`.
        fn click(&mut self, time: f64, at: egui::Pos2) -> Vec<Msg> {
            let button = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let mut msgs = self.frame(time, vec![egui::Event::PointerMoved(at)]).msgs;
            msgs.extend(self.frame(time + 0.016, vec![button(true)]).msgs);
            msgs.extend(self.frame(time + 0.032, vec![button(false)]).msgs);
            msgs
        }
    }

    fn exit_label() -> &'static str {
        i18n::t(Key::FsExit)
    }

    fn tab() -> egui::Event {
        egui::Event::Key {
            key: egui::Key::Tab,
            physical_key: Some(egui::Key::Tab),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }
    }

    #[test]
    fn the_exit_button_is_there_on_entry_and_is_a_button_named_exit_full_screen() {
        let mut rig = Rig::new(false);
        let seen = rig.frame(0.0, Vec::new());
        assert!(!exit_label().is_empty(), "the button has a name");
        let r = seen
            .node(exit_label())
            .expect("the exit button is drawn on entry");
        assert!(
            r.width() >= size::MIN_HIT && r.height() >= size::MIN_HIT,
            "{r:?}"
        );
        assert!(
            seen.node(i18n::t(Key::FsPtz)).is_none(),
            "no PTZ, no PTZ button"
        );
    }

    #[test]
    fn clicking_exit_asks_to_leave_fullscreen() {
        let mut rig = Rig::new(false);
        let at = rig
            .frame(0.0, Vec::new())
            .node(exit_label())
            .expect("drawn")
            .center();
        let msgs = rig.click(0.1, at);
        assert!(
            msgs.iter()
                .any(|m| matches!(m, Msg::ToggleFullscreen(SLOT))),
            "{msgs:?}"
        );
    }

    #[test]
    fn the_exit_button_goes_after_a_few_idle_seconds_and_input_brings_it_back() {
        let mut rig = Rig::new(false);
        rig.frame(0.0, Vec::new());
        rig.frame(SHOW_SECS + 5.0, Vec::new());
        let idle = rig.frame(SHOW_SECS + 6.0, Vec::new());
        assert!(
            idle.node(exit_label()).is_none(),
            "faded away: nothing to click or tab to"
        );
        let moved = rig.frame(
            SHOW_SECS + 7.0,
            vec![egui::Event::PointerMoved(egui::pos2(300.0, 300.0))],
        );
        assert!(
            moved.node(exit_label()).is_some(),
            "pointer input brings it back"
        );
        rig.frame(SHOW_SECS + 30.0, Vec::new());
        let gone = rig.frame(SHOW_SECS + 31.0, Vec::new());
        assert!(gone.node(exit_label()).is_none());
        rig.mem.key_activity = true;
        let keyed = rig.frame(SHOW_SECS + 32.0, Vec::new());
        assert!(
            keyed.node(exit_label()).is_some(),
            "a key press brings it back"
        );
    }

    #[test]
    fn with_reduced_motion_the_exit_button_stays() {
        let mut rig = Rig::new(false);
        motion::set_from_config(&rig.ctx, true);
        rig.frame(0.0, Vec::new());
        rig.frame(100.0, Vec::new());
        let later = rig.frame(101.0, Vec::new());
        assert!(
            later.node(exit_label()).is_some(),
            "no fade away when motion is reduced"
        );
    }

    #[test]
    fn the_exit_button_can_be_reached_with_tab() {
        let mut rig = Rig::new(false);
        rig.frame(0.0, Vec::new());
        let mut reached = false;
        for n in 1..=8 {
            let seen = rig.frame(0.1 * f64::from(n), vec![tab()]);
            if seen.focus.as_deref() == Some(exit_label()) {
                reached = true;
                break;
            }
        }
        assert!(reached, "Tab must land on the exit button");
    }

    #[test]
    fn a_ptz_camera_gets_a_ptz_button_that_puts_the_focus_on_its_tile() {
        let mut rig = Rig::new(true);
        let seen = rig.frame(0.0, Vec::new());
        let ptz = seen
            .node(i18n::t(Key::FsPtz))
            .expect("the PTZ button is drawn");
        let exit = seen.node(exit_label()).expect("drawn");
        assert!(
            ptz.width() >= size::MIN_HIT && ptz.height() >= size::MIN_HIT,
            "{ptz:?}"
        );
        assert!(ptz.max.x <= exit.min.x, "the exit button keeps the corner");
        assert!(!seen.tile_focused);
        let msgs = rig.click(0.1, ptz.center());
        assert!(
            !msgs.iter().any(|m| matches!(m, Msg::ToggleFullscreen(_))),
            "PTZ does not leave fullscreen: {msgs:?}"
        );
        let after = rig.frame(0.2, Vec::new());
        assert!(
            after.tile_focused,
            "the tile has the focus, so its PTZ controls show"
        );
    }

    #[test]
    fn a_camera_with_no_ptz_and_no_presets_has_no_ptz_button_and_the_flag_adds_it() {
        let mut rig = Rig::new(false);
        assert!(
            rig.frame(0.0, Vec::new())
                .node(i18n::t(Key::FsPtz))
                .is_none()
        );
        rig.ptz = true;
        assert!(
            rig.frame(0.1, Vec::new())
                .node(i18n::t(Key::FsPtz))
                .is_some()
        );
    }

    #[test]
    fn nothing_ticks_once_the_bars_and_the_buttons_have_gone() {
        let mut rig = Rig::new(false);
        let shown = rig.frame(0.0, Vec::new());
        assert!(
            shown.repaint_delay <= Duration::from_secs(5),
            "a repaint is due at the deadline: {:?}",
            shown.repaint_delay
        );
        rig.frame(20.0, Vec::new());
        rig.frame(21.0, Vec::new());
        let idle = rig.frame(22.0, Vec::new());
        assert!(idle.node(exit_label()).is_none());
        assert_eq!(
            idle.repaint_delay,
            Duration::MAX,
            "an idle fullscreen view never repaints"
        );
    }

    #[test]
    fn the_pill_sits_at_the_right_end_of_the_top_bar_and_grows_for_ptz() {
        let top = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1280.0, 52.0));
        let one = rect(top, false);
        let two = rect(top, true);
        assert_eq!(one.max, two.max, "the exit button keeps the corner");
        assert_eq!(one.max.x, top.max.x - space::MD);
        assert!((one.center().y - top.center().y).abs() < 0.01);
        assert!(two.width() > one.width());
        assert!(one.contains_rect(Rect::from_center_size(
            one.center(),
            egui::vec2(BUTTON, BUTTON)
        )));
    }

    #[test]
    fn the_buttons_show_for_a_few_seconds_after_input_then_go() {
        assert!(shown(10.0, 10.0, false, false));
        assert!(shown(10.0, 10.0 + SHOW_SECS - 0.1, false, false));
        assert!(!shown(10.0, 10.0 + SHOW_SECS, false, false));
    }

    #[test]
    fn the_buttons_stay_while_pinned_or_when_motion_is_reduced() {
        assert!(shown(0.0, 100.0, true, false), "pointer or focus on them");
        assert!(
            shown(0.0, 100.0, false, true),
            "reduced motion: no fade away"
        );
    }

    #[test]
    fn one_repaint_is_asked_for_only_at_the_hide_deadline() {
        let left = repaint_in(10.0, 12.0, false, false).expect("a deadline is ahead");
        assert!((left - (SHOW_SECS - 2.0)).abs() < 1e-9);
        assert_eq!(repaint_in(10.0, 10.0 + SHOW_SECS, false, false), None);
        assert_eq!(repaint_in(10.0, 12.0, true, false), None, "pinned: no tick");
        assert_eq!(
            repaint_in(10.0, 12.0, false, true),
            None,
            "reduced: no tick"
        );
    }
}
