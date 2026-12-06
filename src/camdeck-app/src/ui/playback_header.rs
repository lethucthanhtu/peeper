//! Header of the playback screen, after the Hearth mockup's playback dialog bar
//! (`docs/design/redesign/a-hearth.html`, `.pop .ph`): camera name, the day picker, the
//! SD/cloud source chips and close, on one 52-point row. Close is the header's only way
//! back to live (the title bar's Playback toggle is the other); a back chevron beside it
//! did the same thing twice (inspection item 15).
//!
//! The header takes plain inputs and returns [`HeaderAction`]s, so the screen that owns the
//! timeline and the player decides what each action does. [`HeaderAction::msg`] maps the
//! actions that already have a [`Msg`]; the source switch is left to the caller.

use eframe::egui::{self, Align, Layout, Pos2, Rect, RichText, Sense, Stroke};

use super::icons::{self, Icon};
use super::playback::{format_day, shift_day};
use super::theme::{self, radius, space, text};
use crate::i18n;
use crate::state::Msg;

/// Height of the header row (mockup: 52 px).
pub const HEADER_H: f32 = 52.0;
/// Below this width the header drops the "Today" text and the title prefix.
const COMPACT_W: f32 = 720.0;
/// Source chip height (mockup `.chip`: 26 px).
const CHIP_H: f32 = 26.0;
/// "Today" button height (mockup `btn sec sm`: 28 px).
const TODAY_H: f32 = 28.0;

/// Where the recordings come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Sd,
    Cloud,
}

/// What the header shows. Every field is plain data, so the header has no tie to the
/// playback state.
#[derive(Clone, Debug)]
pub struct HeaderInput<'a> {
    /// The camera's display name.
    pub camera: &'a str,
    /// The day on screen, `(year, month 1..=12, day 1..=31)`.
    pub day: (i32, u8, u8),
    /// Today's local date; the picker does not go past it.
    pub today: (i32, u8, u8),
    /// The selected source.
    pub source: Source,
    /// The SD source can be picked: false when the camera is known to have no card.
    pub sd: bool,
    /// What the camera reports about its card: present, absent, or unknown.
    pub sd_card: Option<bool>,
    /// The cloud has recordings to play (a cloud plan, or a matching cloud device).
    pub cloud: bool,
    /// Hover text for the SD chip, such as how the card is reached.
    pub sd_hint: Option<&'a str>,
}

/// What the user did in the header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeaderAction {
    /// The close button (the caller also maps Esc to this).
    Close,
    /// Show another day; `day_start_unix` is its local midnight.
    SelectDay {
        day: (i32, u8, u8),
        day_start_unix: i64,
    },
    /// Switch the recording source.
    Source(Source),
}

impl HeaderAction {
    /// The existing message for this action. `Source` has none yet: the caller wires it.
    pub fn msg(self) -> Option<Msg> {
        match self {
            Self::Close => Some(Msg::ClosePlayback),
            Self::SelectDay {
                day,
                day_start_unix,
            } => Some(Msg::PlaybackSelectDay {
                day,
                day_start_unix,
            }),
            Self::Source(_) => None,
        }
    }
}

/// The picker steps forward only up to today.
pub fn can_go_forward(day: (i32, u8, u8), today: (i32, u8, u8)) -> bool {
    day < today
}

/// Draws the header in `rect` and returns what was clicked this frame.
pub fn show(ui: &mut egui::Ui, rect: Rect, input: &HeaderInput<'_>) -> Vec<HeaderAction> {
    let mut actions = Vec::new();
    let p = theme::palette();
    let compact = rect.width() < COMPACT_W;

    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
        ui.set_clip_rect(rect.intersect(ui.clip_rect()));
        ui.painter().rect_filled(rect, 0.0, p.bg_panel);
        ui.painter().hline(
            rect.x_range(),
            rect.bottom() - 0.5,
            Stroke::new(1.0, p.border),
        );
        // Mockup padding: 0 8px 0 16px.
        let inner = Rect::from_min_max(
            Pos2::new(rect.left() + space::SM, rect.top()),
            Pos2::new(rect.right() - space::SM, rect.bottom() - 1.0),
        );

        // The tools take their room first; the title gets what is left.
        let right = ui
            .scope_builder(
                egui::UiBuilder::new()
                    .max_rect(inner)
                    .layout(Layout::right_to_left(Align::Center)),
                |ui| {
                    ui.spacing_mut().item_spacing.x = space::XS;
                    let close =
                        icons::button(ui, Icon::Close, i18n::pb_header_close(), true, false);
                    if close.clicked() {
                        actions.push(HeaderAction::Close);
                    }
                    ui.add_space(space::SM);
                    // Right to left: cloud first so the row reads "SD card, Cloud".
                    source_chips(ui, input, &mut actions);
                    ui.add_space(space::SM);
                    day_picker(ui, input, compact, &mut actions);
                },
            )
            .response
            .rect;

        let left = Rect::from_min_max(
            inner.min,
            Pos2::new((right.left() - space::SM).max(inner.left()), inner.bottom()),
        );
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(left)
                .layout(Layout::left_to_right(Align::Center)),
            |ui| {
                ui.set_clip_rect(left.intersect(ui.clip_rect()));
                ui.spacing_mut().item_spacing.x = space::SM;
                ui.add_space(space::SM);
                icons::glyph(ui, Icon::Playback, 16.0, p.accent);
                let title = if compact {
                    input.camera.to_owned()
                } else {
                    i18n::pb_header_title(input.camera)
                };
                ui.add(
                    egui::Label::new(
                        RichText::new(title)
                            .font(theme::font(text::TITLE))
                            .color(p.text)
                            .strong(),
                    )
                    .truncate(),
                );
            },
        );
    });
    actions
}

/// Previous day, the date, next day and "Today", laid out right to left.
fn day_picker(
    ui: &mut egui::Ui,
    input: &HeaderInput<'_>,
    compact: bool,
    actions: &mut Vec<HeaderAction>,
) {
    let p = theme::palette();
    let on_today = input.day >= input.today;
    let today_label = i18n::playback_today();
    let today = if compact {
        icons::button(ui, Icon::Calendar, today_label, !on_today, false)
    } else {
        ui.add_enabled_ui(!on_today, |ui| today_button(ui, today_label))
            .inner
    };
    if today.clicked() {
        let (day, day_start_unix) = shift_day(input.today, 0);
        actions.push(HeaderAction::SelectDay {
            day,
            day_start_unix,
        });
    }
    ui.add_space(space::XS);
    let next = icons::button(
        ui,
        Icon::ChevronRight,
        i18n::playback_next_day(),
        can_go_forward(input.day, input.today),
        false,
    );
    if next.clicked() {
        let (day, day_start_unix) = shift_day(input.day, 1);
        actions.push(HeaderAction::SelectDay {
            day,
            day_start_unix,
        });
    }
    ui.label(
        RichText::new(format_day(input.day))
            .font(theme::font(text::BODY))
            .color(p.text),
    );
    let prev = icons::button(
        ui,
        Icon::ChevronLeft,
        i18n::playback_prev_day(),
        true,
        false,
    );
    if prev.clicked() {
        let (day, day_start_unix) = shift_day(input.day, -1);
        actions.push(HeaderAction::SelectDay {
            day,
            day_start_unix,
        });
    }
}

/// Mockup `btn sec sm`: calendar icon and "Today" on the raised surface.
fn today_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    let p = theme::palette();
    let enabled = ui.is_enabled();
    let fg = if enabled { p.text } else { p.text_faint };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), theme::font(text::BODY_SM), fg);
    let icon_w = 14.0;
    let pad = 10.0;
    let w = pad + icon_w + space::XS + galley.size().x + pad;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, TODAY_H), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let bg = if enabled && resp.hovered() {
            p.bg_hover
        } else {
            p.bg_raised
        };
        let corner = egui::CornerRadius::same(radius::MD);
        painter.rect_filled(rect, corner, bg);
        painter.rect_stroke(
            rect,
            corner,
            Stroke::new(1.0, p.border),
            egui::StrokeKind::Inside,
        );
        theme::paint_focus_ring(ui, &resp, radius::MD);
        let icon_rect = Rect::from_center_size(
            Pos2::new(rect.left() + pad + icon_w / 2.0, rect.center().y),
            egui::vec2(icon_w, icon_w),
        );
        icons::paint(painter, icon_rect, Icon::Calendar, fg);
        painter.galley(
            Pos2::new(
                icon_rect.right() + space::XS,
                rect.center().y - galley.size().y / 2.0,
            ),
            galley,
            fg,
        );
    }
    resp
}

/// The SD/cloud chips, laid out right to left. A source with no recordings is disabled.
fn source_chips(ui: &mut egui::Ui, input: &HeaderInput<'_>, actions: &mut Vec<HeaderAction>) {
    for (source, label, available) in [
        (Source::Cloud, i18n::pb_source_cloud(), input.cloud),
        (Source::Sd, i18n::pb_source_sd(), input.sd),
    ] {
        let selected = input.source == source;
        let mut resp = chip(ui, label, selected, available, missing_hint(input, source));
        if source == Source::Sd
            && available
            && let Some(hint) = input.sd_hint
        {
            resp = resp.on_hover_text(hint);
        }
        if resp.clicked() && !selected {
            actions.push(HeaderAction::Source(source));
        }
    }
}

/// The hover text of a disabled source chip: a camera with no card says so; otherwise the
/// source simply has no recordings.
fn missing_hint(input: &HeaderInput<'_>, source: Source) -> &'static str {
    if source == Source::Sd && input.sd_card == Some(false) {
        i18n::pb_source_no_card()
    } else {
        i18n::pb_source_missing()
    }
}

/// Mockup `.chip` / `.chip.on`: a 26-point pill; the selected one sits on the soft accent.
fn chip(
    ui: &mut egui::Ui,
    label: &str,
    selected: bool,
    enabled: bool,
    missing: &str,
) -> egui::Response {
    let p = theme::palette();
    let fg = if !enabled {
        p.text_faint
    } else if selected {
        p.text
    } else {
        p.text_muted
    };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), theme::font(text::BODY_SM), fg);
    let w = galley.size().x + 2.0 * 10.0;
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, CHIP_H), sense);
    let name = format!("{}: {label}", i18n::pb_source_group());
    resp.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::RadioButton, enabled, selected, &name)
    });
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let corner = egui::CornerRadius::same(radius::PILL);
        let bg = if selected {
            p.accent_soft
        } else if enabled && resp.hovered() {
            p.bg_hover
        } else {
            p.bg_raised
        };
        painter.rect_filled(rect, corner, bg);
        if !selected {
            painter.rect_stroke(
                rect,
                corner,
                Stroke::new(1.0, p.border),
                egui::StrokeKind::Inside,
            );
        }
        theme::paint_focus_ring(ui, &resp, radius::PILL);
        painter.galley(
            Pos2::new(
                rect.center().x - galley.size().x / 2.0,
                rect.center().y - galley.size().y / 2.0,
            ),
            galley,
            fg,
        );
    }
    if enabled {
        resp
    } else {
        resp.on_hover_text(missing)
    }
}

#[cfg(test)]
mod tests {
    use super::super::theme::size;
    use super::*;
    use crate::i18n::{Key, Lang, tr};

    const TODAY: (i32, u8, u8) = (2026, 3, 10);

    fn input(day: (i32, u8, u8), source: Source, sd: bool, cloud: bool) -> HeaderInput<'static> {
        HeaderInput {
            camera: "Gate",
            day,
            today: TODAY,
            source,
            sd,
            sd_card: None,
            cloud,
            sd_hint: None,
        }
    }

    /// Runs the header in a 1280x52 area; clicks the node labelled `click` if given.
    /// Returns the actions and every labelled node with its bounds and enabled state.
    fn render(
        input: &HeaderInput<'_>,
        width: f32,
        click: Option<&str>,
    ) -> (Vec<HeaderAction>, Vec<(String, Rect, bool)>) {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        ctx.enable_accesskit();
        let area = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(width, 200.0));
        let header = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(width, HEADER_H));
        let mut actions = Vec::new();
        let run = |events: Vec<egui::Event>, actions: &mut Vec<HeaderAction>| {
            let input_raw = egui::RawInput {
                screen_rect: Some(area),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input_raw, |ui| {
                actions.extend(show(ui, header, input));
            });
            out.textures_delta.clear();
            out.platform_output
                .accesskit_update
                .map(|u| {
                    u.nodes
                        .iter()
                        .filter_map(|(_, n)| {
                            let b = n.bounds()?;
                            let r = Rect::from_min_max(
                                egui::pos2(b.x0 as f32, b.y0 as f32),
                                egui::pos2(b.x1 as f32, b.y1 as f32),
                            );
                            n.label().map(|l| (l.to_owned(), r, !n.is_disabled()))
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        };
        let nodes = run(vec![], &mut actions);
        if let Some(label) = click {
            let (_, r, _) = nodes
                .iter()
                .find(|(l, _, _)| l == label)
                .unwrap_or_else(|| panic!("no node {label:?} in {nodes:?}"))
                .clone();
            let pos = r.center();
            for pressed in [true, false] {
                run(
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    &mut actions,
                );
            }
        }
        (actions, nodes)
    }

    fn node<'a>(nodes: &'a [(String, Rect, bool)], label: &str) -> &'a (String, Rect, bool) {
        nodes
            .iter()
            .find(|(l, _, _)| l == label)
            .unwrap_or_else(|| panic!("no node {label:?} in {nodes:?}"))
    }

    fn sd_label() -> String {
        format!("{}: {}", i18n::pb_source_group(), i18n::pb_source_sd())
    }

    fn cloud_label() -> String {
        format!("{}: {}", i18n::pb_source_group(), i18n::pb_source_cloud())
    }

    #[test]
    fn header_shows_title_picker_chips_and_close_in_that_order() {
        let (actions, nodes) = render(&input((2026, 3, 9), Source::Sd, true, true), 1280.0, None);
        assert!(actions.is_empty());
        let prev = node(&nodes, i18n::playback_prev_day()).1;
        let next = node(&nodes, i18n::playback_next_day()).1;
        let today = node(&nodes, i18n::playback_today()).1;
        let sd = node(&nodes, &sd_label()).1;
        let cloud = node(&nodes, &cloud_label()).1;
        let close = node(&nodes, i18n::pb_header_close()).1;
        let xs = [prev, next, today, sd, cloud, close].map(|r| r.center().x);
        assert!(xs.windows(2).all(|w| w[0] < w[1]), "left to right: {xs:?}");
        // Every control sits inside the 52-point row.
        for r in [prev, next, today, sd, cloud, close] {
            assert!(r.top() >= 0.0 && r.bottom() <= HEADER_H, "{r:?}");
        }
        assert!((sd.height() - CHIP_H).abs() < 0.5);
        assert!((today.height() - TODAY_H).abs() < 0.5);
        assert!((close.height() - size::ICON_BUTTON).abs() < 0.5);
    }

    #[test]
    fn close_is_the_one_way_back_to_live_in_the_header() {
        let i = input(TODAY, Source::Sd, true, false);
        let (_, nodes) = render(&i, 1280.0, None);
        assert!(
            nodes
                .iter()
                .all(|(l, _, _)| l != i18n::playback_back_to_live()),
            "{nodes:?}"
        );
        let (a, _) = render(&i, 1280.0, Some(i18n::pb_header_close()));
        assert_eq!(a, vec![HeaderAction::Close]);
        assert!(matches!(
            HeaderAction::Close.msg(),
            Some(Msg::ClosePlayback)
        ));
    }

    #[test]
    fn day_picker_steps_days_and_stops_at_today() {
        let i = input((2026, 3, 1), Source::Sd, true, false);
        let (a, _) = render(&i, 1280.0, Some(i18n::playback_prev_day()));
        assert_eq!(a.len(), 1);
        let HeaderAction::SelectDay { day, .. } = a[0] else {
            panic!("{a:?}")
        };
        assert_eq!(day, (2026, 2, 28));
        let (a, _) = render(&i, 1280.0, Some(i18n::playback_next_day()));
        assert!(matches!(
            a[..],
            [HeaderAction::SelectDay {
                day: (2026, 3, 2),
                ..
            }]
        ));
        let (a, _) = render(&i, 1280.0, Some(i18n::playback_today()));
        assert!(matches!(
            a[..],
            [HeaderAction::SelectDay { day: TODAY, .. }]
        ));
        let msg = a[0].msg();
        assert!(matches!(
            msg,
            Some(Msg::PlaybackSelectDay { day: TODAY, .. })
        ));

        // On today, "next day" and "Today" are disabled and do nothing.
        let on_today = input(TODAY, Source::Sd, true, false);
        let (_, nodes) = render(&on_today, 1280.0, None);
        assert!(!node(&nodes, i18n::playback_next_day()).2);
        assert!(!node(&nodes, i18n::playback_today()).2);
        assert!(node(&nodes, i18n::playback_prev_day()).2);
        let (a, _) = render(&on_today, 1280.0, Some(i18n::playback_next_day()));
        assert!(a.is_empty(), "{a:?}");
        let (a, _) = render(&on_today, 1280.0, Some(i18n::playback_today()));
        assert!(a.is_empty(), "{a:?}");
    }

    #[test]
    fn can_go_forward_only_before_today() {
        assert!(can_go_forward((2026, 3, 9), TODAY));
        assert!(can_go_forward((2025, 12, 31), TODAY));
        assert!(!can_go_forward(TODAY, TODAY));
        assert!(!can_go_forward((2026, 3, 11), TODAY));
    }

    #[test]
    fn source_chips_switch_only_to_an_available_other_source() {
        let both = input(TODAY, Source::Sd, true, true);
        let (a, _) = render(&both, 1280.0, Some(&cloud_label()));
        assert_eq!(a, vec![HeaderAction::Source(Source::Cloud)]);
        assert!(a[0].msg().is_none(), "the caller wires the source switch");
        // The selected chip does nothing.
        let (a, _) = render(&both, 1280.0, Some(&sd_label()));
        assert!(a.is_empty(), "{a:?}");
        // A source with no recordings is disabled.
        let sd_only = input(TODAY, Source::Sd, true, false);
        let (_, nodes) = render(&sd_only, 1280.0, None);
        assert!(!node(&nodes, &cloud_label()).2);
        let (a, _) = render(&sd_only, 1280.0, Some(&cloud_label()));
        assert!(a.is_empty(), "{a:?}");
        let cloud_on = input(TODAY, Source::Cloud, false, true);
        let (a, _) = render(&cloud_on, 1280.0, Some(&sd_label()));
        assert!(a.is_empty(), "{a:?}");
    }

    #[test]
    fn disabled_sd_chip_shows_no_card_hint() {
        let mut no_card = input(TODAY, Source::Cloud, false, true);
        no_card.sd_card = Some(false);
        assert_eq!(
            missing_hint(&no_card, Source::Sd),
            i18n::pb_source_no_card()
        );
        assert_eq!(
            missing_hint(&no_card, Source::Cloud),
            i18n::pb_source_missing()
        );
        let (_, nodes) = render(&no_card, 1280.0, None);
        assert!(!node(&nodes, &sd_label()).2);
        let (a, _) = render(&no_card, 1280.0, Some(&sd_label()));
        assert!(a.is_empty(), "{a:?}");

        let empty_day = input(TODAY, Source::Cloud, false, true);
        assert_eq!(
            missing_hint(&empty_day, Source::Sd),
            i18n::pb_source_missing()
        );
        assert_ne!(i18n::pb_source_no_card(), i18n::pb_source_missing());
    }

    #[test]
    fn narrow_header_keeps_every_control_inside_its_row() {
        let i = input((2026, 3, 9), Source::Cloud, true, true);
        let (a, nodes) = render(&i, 520.0, Some(i18n::playback_today()));
        assert!(matches!(
            a[..],
            [HeaderAction::SelectDay { day: TODAY, .. }]
        ));
        for label in [
            i18n::playback_prev_day().to_owned(),
            i18n::playback_next_day().to_owned(),
            sd_label(),
            cloud_label(),
            i18n::pb_header_close().to_owned(),
        ] {
            let r = node(&nodes, &label).1;
            assert!(r.left() >= 0.0 && r.right() <= 520.0, "{label}: {r:?}");
        }
    }

    #[test]
    fn header_strings_exist_in_english_and_vietnamese() {
        let pairs = [
            (Key::PbHeaderTitle, "Playback · {name}", "Phát lại · {name}"),
            (Key::PbHeaderClose, "Close (Esc)", "Đóng (Esc)"),
            (Key::PbSourceGroup, "Recording source", "Nguồn ghi hình"),
            (Key::PbSourceSd, "SD card", "Thẻ nhớ"),
            (Key::PbSourceCloud, "Cloud", "Cloud"),
            (
                Key::PbSourceMissing,
                "No recordings from this source",
                "Nguồn này không có bản ghi",
            ),
        ];
        for (key, en, vi) in pairs {
            assert_eq!(tr(Lang::En, key), en);
            assert_eq!(tr(Lang::Vi, key), vi);
        }
    }
}
