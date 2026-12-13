//! The screens around the map: the empty state, the build in progress, the failure banner and
//! the side panel (confidence, the one question, the camera editor, blind spots, live stories).

use eframe::egui::{self, RichText};

use camdeck_sitemap::build::{Answer, BuildState, Question};

use super::markers::{Ctx, set_a11y};
use super::{ViewState, measure, sweep, words};
use super::{edit, facing};
use crate::i18n::{self, Key};
use crate::sitemap::SitemapMsg;
use crate::state::{AppState, Msg};
use crate::story::site::Site;
use crate::ui::story_card;
use crate::ui::story_card::text::fill;
use crate::ui::theme::{self, ButtonKind, radius, space};

fn send(msgs: &mut Vec<Msg>, m: SitemapMsg) {
    msgs.push(Msg::Sitemap(m));
}

/// A button that also tells a screen reader its name.
pub(super) fn button(ui: &mut egui::Ui, kind: ButtonKind, label: &str) -> egui::Response {
    button_if(ui, kind, label, true)
}

/// Like [`button`], but greyed out and marked disabled for a screen reader when `enabled` is false.
pub(super) fn button_if(
    ui: &mut egui::Ui,
    kind: ButtonKind,
    label: &str,
    enabled: bool,
) -> egui::Response {
    let resp = theme::add_button(ui, kind, label, enabled);
    set_a11y(ui, &resp, egui::Role::Button, label, None);
    if !enabled {
        ui.ctx()
            .accesskit_node_builder(resp.id, |node| node.set_disabled());
    }
    resp
}

/// A wrapped paragraph in the muted body colour.
pub(super) fn note(ui: &mut egui::Ui, text: &str) {
    ui.label(
        RichText::new(text)
            .size(theme::text::BODY_SM)
            .color(theme::palette().text_muted),
    );
}

/// A section title.
pub(super) fn heading(ui: &mut egui::Ui, text: &str) {
    ui.add_space(space::MD);
    ui.label(RichText::new(text).font(theme::font_semibold(theme::text::BODY)));
    ui.add_space(space::XS);
}

/// No map yet: a banner above the area sketch with what a built map adds, and the "Build map
/// from cameras" button (or what is missing first).
pub fn empty(
    ui: &mut egui::Ui,
    has_cameras: bool,
    mem: &mut ViewState,
    state: &AppState,
    msgs: &mut Vec<Msg>,
) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            note(ui, i18n::t(Key::SmEmptyBody));
            note(ui, i18n::t(Key::SmEmptyHint));
        });
        if has_cameras {
            if button(ui, ButtonKind::Primary, i18n::t(Key::SmBuild)).clicked() {
                sweep::start(mem, state, msgs);
            }
        } else {
            note(ui, i18n::t(Key::SmNoCameras));
        }
    });
    if has_cameras {
        sweep::option(ui, mem, state);
    }
}

/// The saved map could not be read: say so and offer nothing that would replace the file.
pub fn unreadable(ui: &mut egui::Ui) {
    ui.vertical_centered(|ui| {
        ui.add_space(space::LG * 2.0);
        note(ui, i18n::t(Key::SmUnreadable));
    });
}

/// The build is running: one line of progress and a Cancel button.
pub fn building(ui: &mut egui::Ui, build: &BuildState, msgs: &mut Vec<Msg>) {
    let line = match build {
        BuildState::Analysing { done, of } => fill(
            Key::SmFinding,
            &[("done", &done.to_string()), ("n", &of.to_string())],
        ),
        BuildState::Draft => i18n::t(Key::SmPlacing).to_owned(),
        _ => i18n::t(Key::SmCapturing).to_owned(),
    };
    ui.vertical_centered(|ui| {
        ui.add_space(space::LG * 2.0);
        ui.label(
            RichText::new(i18n::t(Key::SmBuildingTitle))
                .font(theme::font_semibold(theme::text::TITLE)),
        );
        ui.add_space(space::SM);
        note(ui, &line);
        ui.add_space(space::MD);
        if button(ui, ButtonKind::Secondary, i18n::t(Key::Cancel)).clicked() {
            send(msgs, SitemapMsg::CancelBuild);
        }
    });
}

/// The build failed. The text is always the same kind sentence; the raw error stays in the log.
/// `offer_build` adds the Build map button and the sweep option under it (when there is no map
/// to rebuild from the side panel), so a ticked sweep is never started without its consent text.
pub fn failed(
    ui: &mut egui::Ui,
    offer_build: bool,
    mem: &mut ViewState,
    state: &AppState,
    msgs: &mut Vec<Msg>,
) {
    let p = theme::palette();
    egui::Frame::new()
        .fill(p.danger_bg)
        .stroke(egui::Stroke::new(1.0, p.danger))
        .corner_radius(radius::MD)
        .inner_margin(space::SM)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(i18n::t(Key::SmFailed)).color(p.text));
            if !offer_build {
                return;
            }
            if button(ui, ButtonKind::Primary, i18n::t(Key::SmBuild)).clicked() {
                sweep::start(mem, state, msgs);
            }
            sweep::option(ui, mem, state);
        });
}

/// The side panel beside the map.
pub fn side(ui: &mut egui::Ui, cx: &Ctx, mem: &mut ViewState, stories: &Site, msgs: &mut Vec<Msg>) {
    ui.set_width(ui.available_width());
    confidence(ui, cx, mem, msgs);
    super::result::show(ui, cx.state, msgs);
    if let BuildState::Asking(q) = cx.state.sitemap.build.state() {
        match q {
            Question::CameraHeading { cam, guess_deg } => {
                facing::card(ui, cx, mem, q, (cam, *guess_deg), msgs);
            }
            _ => question(ui, cx, mem, q, msgs),
        }
    }
    edit::camera(ui, cx, mem, msgs);
    let open = mem.selected.as_ref().map(|v| &v.camera);
    crate::ui::map::side::show(ui, cx.state, cx.unplaced, open, msgs);
    super::build3d::section(ui, cx, msgs);
    edit::blind_spots(ui, cx, mem, msgs);
    live_stories(ui, stories);
}

/// How sure the map is overall, in words, and the way to build it again.
fn confidence(ui: &mut egui::Ui, cx: &Ctx, mem: &mut ViewState, msgs: &mut Vec<Msg>) {
    ui.label(
        RichText::new(words::confidence_line(&cx.site.scale))
            .font(theme::font_semibold(theme::text::BODY)),
    );
    note(ui, &words::scale_line(&cx.site.scale));
    let unlinked: Vec<String> = words::unlinked(cx.site)
        .into_iter()
        .map(|k| cx.name(k))
        .collect();
    if !unlinked.is_empty() {
        note(ui, &words::unlinked_line(&unlinked));
    }
    sweep::reach_lines(ui, cx);
    measure::lines(ui, cx, mem, msgs);
    let read_only = cx.state.sitemap.read_only;
    if read_only {
        note(ui, i18n::t(Key::SmReadOnly));
    }
    ui.add_space(space::SM);
    if button_if(
        ui,
        ButtonKind::Secondary,
        i18n::t(Key::SmRebuild),
        !read_only,
    )
    .clicked()
    {
        sweep::start(mem, cx.state, msgs);
    }
    sweep::option(ui, mem, cx.state);
}

/// The one question the map asks: Yes, a value of your own, or Skip.
fn question(ui: &mut egui::Ui, cx: &Ctx, mem: &mut ViewState, q: &Question, msgs: &mut Vec<Msg>) {
    let p = theme::palette();
    ui.add_space(space::MD);
    egui::Frame::new()
        .fill(p.bg_card)
        .stroke(egui::Stroke::new(1.0, p.border))
        .corner_radius(radius::MD)
        .inner_margin(space::SM)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(words::question(q, |k| cx.name(k)));
            ui.add_space(space::SM);
            ui.horizontal_wrapped(|ui| {
                if button(ui, ButtonKind::Primary, i18n::t(Key::SmYes)).clicked() {
                    answer(mem, msgs, Answer::Yes);
                }
                if button(ui, ButtonKind::Secondary, i18n::t(Key::SmItsValue)).clicked() {
                    mem.typing_value = !mem.typing_value;
                    mem.focus_value = mem.typing_value;
                    if mem.typing_value && mem.value.is_empty() {
                        mem.value = words::num(q.guess());
                    }
                }
                if button(ui, ButtonKind::Ghost, i18n::t(Key::Skip)).clicked() {
                    answer(mem, msgs, Answer::Skip);
                }
            });
            if mem.typing_value {
                value_row(ui, mem, msgs);
            }
        });
}

/// The "It's ___ m" field with Set and Cancel.
fn value_row(ui: &mut egui::Ui, mem: &mut ViewState, msgs: &mut Vec<Msg>) {
    ui.add_space(space::SM);
    ui.horizontal_wrapped(|ui| {
        let field = ui.add(
            egui::TextEdit::singleline(&mut mem.value)
                .hint_text(i18n::t(Key::SmValueA11y))
                .desired_width(80.0),
        );
        set_a11y(
            ui,
            &field,
            egui::Role::TextInput,
            i18n::t(Key::SmValueA11y),
            None,
        );
        if std::mem::take(&mut mem.focus_value) {
            field.request_focus();
        }
        let enter = theme::text_edit_enter(ui, &field);
        let set = button(ui, ButtonKind::Primary, i18n::t(Key::SmSetValue)).clicked();
        if (set || enter)
            && let Some(v) = edit::parse_positive(&mem.value)
        {
            answer(mem, msgs, Answer::Value(v));
        }
        if button(ui, ButtonKind::Ghost, i18n::t(Key::Cancel)).clicked() {
            mem.typing_value = false;
        }
    });
}

pub(super) fn answer(mem: &mut ViewState, msgs: &mut Vec<Msg>, a: Answer) {
    mem.typing_value = false;
    mem.value.clear();
    send(msgs, SitemapMsg::Answer(a));
}

/// The stories that are live now, as the same cards the story window shows.
fn live_stories(ui: &mut egui::Ui, stories: &Site) {
    if stories.stories.is_empty() {
        return;
    }
    heading(ui, i18n::t(Key::SmStoriesTitle));
    for story in &stories.stories {
        story_card::card(ui, stories, story);
        ui.add_space(space::XS);
    }
}
