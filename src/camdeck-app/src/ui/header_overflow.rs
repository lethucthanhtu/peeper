//! The content header (title, summary, page buttons, layout switch, header tools) and what it
//! does in a narrow window.
//!
//! Wide, everything sits in one row. As the room shrinks the summary text goes first, then the
//! Eco and refresh buttons fold into a "More actions" menu, and last the fullscreen button. The
//! page buttons and the layout switch never fold: they are what the grid needs.

use eframe::egui::{self, Align, Layout, RichText};

use camdeck_core::ids::DeviceId;

use super::icons::{self, Icon};
use super::menu;
use super::shell::{self, HEADER_H, SWITCH_W};
use super::theme::{self, size, space, text};
use crate::i18n::{self, Key};
use crate::state::{AppState, Msg};

/// How many header tools there are: Eco, refresh and fullscreen, in that order.
const TOOLS: usize = 3;

/// The widths (in points) of the header parts that have to fit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Widths {
    /// The title text.
    pub title: f32,
    /// The grid summary text.
    pub summary: f32,
    /// The page buttons and the page counter, 0 with a single page.
    pub nav: f32,
}

/// What the header shows at a given width.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    /// Whether the grid summary text is shown.
    pub summary: bool,
    /// How many tools, counted from the first (Eco), are folded into the More menu.
    pub folded: usize,
}

/// Width of the tool buttons when `folded` of them sit in the More menu: the remaining tools
/// plus the More button itself, with `gap` between them.
fn tools_width(folded: usize, gap: f32) -> f32 {
    let buttons = TOOLS - folded + usize::from(folded > 0);
    if buttons == 0 {
        return 0.0;
    }
    buttons as f32 * size::ICON_BUTTON + (buttons - 1) as f32 * gap
}

/// The room the header needs for `plan`: the left texts, the page buttons, the switch and the
/// tools, with the gaps between them.
fn needed(w: &Widths, plan: Plan, gap: f32) -> f32 {
    let summary = if plan.summary {
        space::SM + gap + w.summary
    } else {
        0.0
    };
    w.title + summary + 2.0 * gap + right_width(w, plan, gap)
}

/// Width of the right-hand block: page buttons, switch and tools.
fn right_width(w: &Widths, plan: Plan, gap: f32) -> f32 {
    w.nav + SWITCH_W + space::SM + gap + tools_width(plan.folded, gap)
}

/// Picks what to show in `avail` points: everything if it fits, else drop the summary, then
/// fold Eco and refresh into the More menu, then fullscreen too. When even that does not fit,
/// the most folded plan is returned.
pub fn plan(avail: f32, w: &Widths, gap: f32) -> Plan {
    // Folding a single tool saves nothing (the More button takes its place), so the steps go
    // from none folded to two.
    let steps = [
        Plan {
            summary: true,
            folded: 0,
        },
        Plan {
            summary: false,
            folded: 0,
        },
        Plan {
            summary: false,
            folded: 2,
        },
        Plan {
            summary: false,
            folded: TOOLS,
        },
    ];
    steps
        .into_iter()
        .find(|p| needed(w, *p, gap) <= avail)
        .unwrap_or(steps[steps.len() - 1])
}

/// The header above the grid: title, the grid summary, the page buttons, the 1/4/9/16 switch,
/// then the Eco leaf, refresh and fullscreen at the right edge (or in a More menu when they do
/// not fit).
pub fn header(ui: &mut egui::Ui, state: &AppState, selected: Option<&DeviceId>) -> Vec<Msg> {
    let p = theme::palette();
    let mut msgs = Vec::new();
    let pages = state.layout.pages.len().max(1);
    let page_label = (pages > 1).then(|| i18n::page_of(state.page + 1, pages));
    let measure =
        |s: String, font: egui::FontId| ui.painter().layout_no_wrap(s, font, p.text_muted).size().x;
    let gap = space::XS;
    let summary_text =
        i18n::content_grid_summary(shell::grid_side(state.layout.grid.tiles() as u8));
    let widths = Widths {
        title: measure(
            i18n::content_title().to_owned(),
            theme::font_semibold(text::HEADING),
        ),
        summary: measure(summary_text.clone(), theme::font(text::BODY_SM)),
        nav: page_label.as_ref().map_or(0.0, |s| {
            2.0 * size::ICON_BUTTON
                + measure(s.clone(), theme::font(text::CAPTION))
                + 2.0 * gap
                + space::SM
        }),
    };
    let plan = plan(ui.available_width(), &widths, gap);

    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), HEADER_H),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = gap;
            ui.label(
                RichText::new(i18n::content_title())
                    .font(theme::font_semibold(text::HEADING))
                    .color(p.text),
            );
            if plan.summary {
                ui.add_space(space::SM);
                ui.label(
                    RichText::new(summary_text)
                        .font(theme::font(text::BODY_SM))
                        .color(p.text_muted),
                );
            }
            let right = right_width(&widths, plan, gap);
            ui.add_space((ui.available_width() - right - gap).max(0.0));

            if let Some(label) = page_label {
                msgs.extend(page_buttons(ui, state, pages, label));
            }
            msgs.extend(shell::layout_switch(ui, state));
            ui.add_space(space::SM);
            msgs.extend(tools(ui, state, selected, plan.folded));
        },
    );
    msgs
}

/// The previous and next page buttons around the "page n of m" counter.
fn page_buttons(ui: &mut egui::Ui, state: &AppState, pages: usize, label: String) -> Vec<Msg> {
    let p = theme::palette();
    let mut msgs = Vec::new();
    if icons::button(
        ui,
        Icon::ChevronLeft,
        i18n::prev_page(),
        state.page > 0,
        false,
    )
    .clicked()
    {
        msgs.push(Msg::PrevPage);
    }
    ui.label(
        RichText::new(label)
            .font(theme::font(text::CAPTION))
            .color(p.text_muted),
    );
    if icons::button(
        ui,
        Icon::ChevronRight,
        i18n::next_page(),
        state.page + 1 < pages,
        false,
    )
    .clicked()
    {
        msgs.push(Msg::NextPage);
    }
    ui.add_space(space::SM);
    msgs
}

/// The tools at the right edge. The first `folded` of Eco, refresh and fullscreen are in the
/// More menu, which then comes first; the rest are buttons.
fn tools(
    ui: &mut egui::Ui,
    state: &AppState,
    selected: Option<&DeviceId>,
    folded: usize,
) -> Vec<Msg> {
    let mut msgs = Vec::new();
    let retry = shell::refresh_targets(state);
    let slot = shell::fullscreen_slot(state, selected);
    let full = state.fullscreen.is_some();
    let eco = state.settings.eco;

    if folded > 0 {
        msgs.extend(more_menu(ui, folded, eco, &retry, slot, full));
    }
    if folded == 0 && shell::eco_toggle(ui, eco).clicked() {
        msgs.push(Msg::SetEco(!eco));
    }
    if folded <= 1 {
        let tip = refresh_tip(retry.is_empty());
        let resp = icons::button(ui, Icon::Refresh, tip, !retry.is_empty(), false);
        name_refresh(ui, &resp, tip);
        if resp.clicked() {
            msgs.extend(retry.iter().cloned().map(Msg::Retry));
        }
    }
    if folded <= 2 {
        let (icon, tip) = fullscreen_look(full);
        if icons::button(ui, icon, tip, slot.is_some(), full).clicked()
            && let Some(slot) = slot
        {
            msgs.push(Msg::ToggleFullscreen(slot));
        }
    }
    msgs
}

/// The sentence the refresh button says on hover: what a click does, or that nothing needs it.
fn refresh_tip(none_to_retry: bool) -> &'static str {
    i18n::t(if none_to_retry {
        Key::HeaderRefreshNone
    } else {
        Key::HeaderRefresh
    })
}

/// The icon and hover text of the fullscreen button.
fn fullscreen_look(full: bool) -> (Icon, &'static str) {
    if full {
        (Icon::ExitFullscreen, i18n::t(Key::ExitFullscreen))
    } else {
        (Icon::Fullscreen, i18n::t(Key::HeaderFullscreen))
    }
}

/// Gives the refresh button the accessible name "Refresh" and moves its status sentence to the
/// description, so a screen reader hears a short name first and the detail after.
fn name_refresh(ui: &egui::Ui, resp: &egui::Response, status: &str) {
    ui.ctx().accesskit_node_builder(resp.id, |node| {
        node.set_label(i18n::t(Key::Refresh));
        node.set_description(status);
    });
}

/// The "..." button and its menu with the tools that did not fit.
fn more_menu(
    ui: &mut egui::Ui,
    folded: usize,
    eco: bool,
    retry: &[DeviceId],
    slot: Option<usize>,
    full: bool,
) -> Vec<Msg> {
    let mut msgs = Vec::new();
    let label = i18n::t(Key::ShellHeaderMore);
    let btn = icons::button(ui, Icon::More, label, true, false);
    let popup = egui::Popup::menu(&btn);
    menu::list(popup, ui.ctx(), "camdeck.header.more", |ui| {
        if folded > 0
            && menu::choice_action(ui, Icon::Leaf, i18n::t(Key::SettingsEco), eco).clicked()
        {
            msgs.push(Msg::SetEco(!eco));
        }
        if folded > 1 {
            let tip = refresh_tip(retry.is_empty());
            let on = !retry.is_empty();
            if ui
                .add_enabled_ui(on, |ui| {
                    menu::action(ui, Icon::Refresh, i18n::t(Key::Refresh))
                })
                .inner
                .on_hover_text(tip)
                .clicked()
            {
                msgs.extend(retry.iter().cloned().map(Msg::Retry));
            }
        }
        if folded > 2 {
            let (icon, tip) = fullscreen_look(full);
            let resp = ui
                .add_enabled_ui(slot.is_some(), |ui| menu::action(ui, icon, tip))
                .inner;
            if resp.clicked()
                && let Some(slot) = slot
            {
                msgs.push(Msg::ToggleFullscreen(slot));
            }
        }
    });
    msgs
}

#[cfg(test)]
mod tests {
    use super::*;

    const GAP: f32 = space::XS;
    /// Tall enough for the open More menu.
    const SCREEN_H: f32 = 240.0;

    fn widths() -> Widths {
        Widths {
            title: 80.0,
            summary: 90.0,
            nav: 0.0,
        }
    }

    #[test]
    fn a_wide_header_shows_everything() {
        let p = plan(900.0, &widths(), GAP);
        assert_eq!(
            p,
            Plan {
                summary: true,
                folded: 0
            }
        );
    }

    #[test]
    fn the_summary_goes_first_then_the_tools_fold_into_the_more_menu() {
        let w = widths();
        let step = |folded, summary| Plan { summary, folded };
        let mut seen = vec![step(0, true)];
        // Shrink the room a point at a time and record each distinct plan, in order.
        let mut avail = needed(&w, step(0, true), GAP);
        while avail > 0.0 {
            avail -= 1.0;
            let p = plan(avail, &w, GAP);
            if seen.last() != Some(&p) {
                seen.push(p);
            }
        }
        assert_eq!(
            seen,
            vec![
                step(0, true),
                step(0, false),
                step(2, false),
                step(3, false)
            ]
        );
    }

    #[test]
    fn page_buttons_take_room_so_the_summary_goes_sooner() {
        let single = widths();
        let paged = Widths {
            nav: 100.0,
            ..widths()
        };
        let full = Plan {
            summary: true,
            folded: 0,
        };
        let room = needed(&single, full, GAP);
        assert_eq!(plan(room, &single, GAP), full);
        assert!(!plan(room, &paged, GAP).summary);
    }

    #[test]
    fn folded_tools_always_leave_the_more_button() {
        assert_eq!(tools_width(0, GAP), 3.0 * size::ICON_BUTTON + 2.0 * GAP);
        assert_eq!(tools_width(1, GAP), 3.0 * size::ICON_BUTTON + 2.0 * GAP);
        assert_eq!(tools_width(2, GAP), 2.0 * size::ICON_BUTTON + GAP);
        assert_eq!(tools_width(3, GAP), size::ICON_BUTTON);
    }

    // -----------------------------------------------------------------------------------------
    // egui and AccessKit
    // -----------------------------------------------------------------------------------------

    use camdeck_core::ids::DeviceId as Id;

    struct Harness {
        ctx: egui::Context,
        state: AppState,
        width: f32,
        time: f64,
        msgs: Vec<Msg>,
    }

    impl Harness {
        fn new(width: f32, pages: bool) -> Self {
            let ctx = egui::Context::default();
            i18n::install_fonts(&ctx);
            theme::install(&ctx);
            theme::set_mode(theme::ThemeMode::Dark);
            ctx.enable_accesskit();
            let (a, b) = (Id::lan("cam-1"), Id::lan("cam-2"));
            let state = shell::tests::state_with(&[(&a, "Front door"), (&b, "Back yard")], pages);
            Self {
                ctx,
                state,
                width,
                time: 0.0,
                msgs: Vec::new(),
            }
        }

        fn frame(&mut self, events: Vec<egui::Event>) -> egui::FullOutput {
            self.time += 0.1;
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(self.width, SCREEN_H),
                )),
                time: Some(self.time),
                events,
                ..egui::RawInput::default()
            };
            let (state, msgs) = (&self.state, &mut self.msgs);
            let mut out = self.ctx.run_ui(input, |ui| {
                msgs.extend(header(ui, state, None));
            });
            out.textures_delta.clear();
            out
        }

        /// Several quiet frames, so sizes and the hit test settle.
        fn settle(&mut self) -> egui::FullOutput {
            let mut out = self.frame(vec![]);
            for _ in 0..4 {
                out = self.frame(vec![]);
            }
            out
        }

        fn click(&mut self, at: egui::Pos2) {
            let press = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            self.frame(vec![egui::Event::PointerMoved(at)]);
            self.frame(vec![press(true)]);
            self.frame(vec![press(false)]);
            self.settle();
        }
    }

    fn nodes(out: &egui::FullOutput) -> Vec<&egui::accesskit::Node> {
        out.platform_output
            .accesskit_update
            .as_ref()
            .map(|u| u.nodes.iter().map(|(_, n)| n).collect())
            .unwrap_or_default()
    }

    fn find<'a>(
        out: &'a egui::FullOutput,
        role: egui::accesskit::Role,
        label: &str,
    ) -> Option<&'a egui::accesskit::Node> {
        nodes(out)
            .into_iter()
            .find(|n| n.role() == role && n.label() == Some(label))
    }

    fn centre(n: &egui::accesskit::Node) -> egui::Pos2 {
        let r = n.bounds().expect("bounds");
        egui::pos2(((r.x0 + r.x1) / 2.0) as f32, ((r.y0 + r.y1) / 2.0) as f32)
    }

    /// The rect of every visible control and text of the header.
    fn parts(out: &egui::FullOutput) -> Vec<(String, egui::Rect)> {
        use egui::accesskit::Role;
        nodes(out)
            .into_iter()
            .filter(|n| {
                matches!(
                    n.role(),
                    Role::Button | Role::CheckBox | Role::RadioButton | Role::Label
                )
            })
            .filter_map(|n| {
                let b = n.bounds()?;
                let rect = egui::Rect::from_min_max(
                    egui::pos2(b.x0 as f32, b.y0 as f32),
                    egui::pos2(b.x1 as f32, b.y1 as f32),
                );
                let name = n.label().or(n.value()).unwrap_or("").to_owned();
                (rect.width() > 0.0 && rect.height() > 0.0).then_some((name, rect))
            })
            .collect()
    }

    /// Every header part is inside the screen and none covers another.
    fn assert_fits(width: f32, pages: bool) {
        let mut h = Harness::new(width, pages);
        let out = h.settle();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, SCREEN_H));
        let parts = parts(&out);
        assert!(parts.len() >= 5, "the header has parts: {parts:?}");
        for (name, r) in &parts {
            assert!(
                screen.contains_rect(*r),
                "{name:?} {r:?} is outside {screen:?} at {width} px"
            );
        }
        for (i, (an, a)) in parts.iter().enumerate() {
            for (bn, b) in &parts[i + 1..] {
                let overlap = a.intersect(*b);
                assert!(
                    overlap.width() < 1.0 || overlap.height() < 1.0,
                    "{an:?} {a:?} overlaps {bn:?} {b:?} at {width} px"
                );
            }
        }
    }

    #[test]
    fn at_640_wide_the_header_stays_inside_the_window_with_no_overlap() {
        // 640 less the 64 px rail and the 14 px content margins, camera list collapsed.
        let room = 640.0 - size::RAIL_W - 28.0;
        assert_fits(room, false);
        assert_fits(room, true);
    }

    #[test]
    fn a_wide_header_keeps_every_tool_as_a_button() {
        let mut h = Harness::new(900.0, false);
        let out = h.settle();
        assert!(
            find(
                &out,
                egui::accesskit::Role::Button,
                i18n::t(Key::ShellHeaderMore)
            )
            .is_none()
        );
        assert!(
            find(
                &out,
                egui::accesskit::Role::CheckBox,
                i18n::t(Key::SettingsEco)
            )
            .is_some()
        );
    }

    #[test]
    fn a_narrow_header_folds_the_tools_into_a_more_menu_that_sends_the_same_messages() {
        let mut h = Harness::new(300.0, false);
        let out = h.settle();
        let more = find(
            &out,
            egui::accesskit::Role::Button,
            i18n::t(Key::ShellHeaderMore),
        )
        .expect("a More actions button");
        assert!(
            find(
                &out,
                egui::accesskit::Role::CheckBox,
                i18n::t(Key::SettingsEco)
            )
            .is_none(),
            "Eco is in the menu, not in the row"
        );
        let at = centre(more);
        h.click(at);
        let out = h.settle();
        let eco = find(
            &out,
            egui::accesskit::Role::MenuItemCheckBox,
            i18n::t(Key::SettingsEco),
        )
        .expect("an Eco item in the open menu");
        let eco_at = centre(eco);
        h.msgs.clear();
        h.click(eco_at);
        assert!(
            h.msgs.iter().any(|m| matches!(m, Msg::SetEco(true))),
            "the Eco item sends SetEco(true); {} messages came out",
            h.msgs.len()
        );
    }

    #[test]
    fn the_refresh_button_is_named_refresh_and_describes_its_status() {
        let mut h = Harness::new(900.0, false);
        let out = h.settle();
        let name = i18n::t(Key::Refresh);
        let btn = find(&out, egui::accesskit::Role::Button, name).expect("a Refresh button");
        assert_eq!(
            btn.description(),
            Some(i18n::t(Key::HeaderRefreshNone)),
            "the status sentence is the description"
        );
    }
}
