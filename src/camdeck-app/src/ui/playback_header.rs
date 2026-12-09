//! Header of the playback screen, after the Hearth mockup's playback dialog bar
//! (`docs/design/redesign/a-hearth.html`, `.pop .ph`): camera name, the day picker, the
//! SD/cloud source chips and close, on one 52-point row. Close is the header's only way
//! back to live (the title bar's Playback toggle is the other); a back chevron beside it
//! did the same thing twice (inspection item 15).
//!
//! The header takes plain inputs and returns [`HeaderAction`]s, so the screen that owns the
//! timeline and the player decides what each action does. [`HeaderAction::msg`] maps the
//! actions that already have a [`Msg`]; the source switch is left to the caller.

use eframe::egui::{self, Align, Layout, Pos2, Rect, Sense, Stroke};

use super::icons::{self, Icon};
use super::playback::{format_day, shift_day};
use super::theme::{self, size, space, text};
use crate::i18n;
use crate::state::Msg;

mod calendar;
mod sources;
pub use calendar::{note_recorded, recorded_days};
pub use sources::Listed;

/// Height of the header row (mockup: 52 px).
pub const HEADER_H: f32 = size::POPUP_HEADER_H;
/// Below this width the header drops the "Today" text and the title prefix.
const COMPACT_W: f32 = 720.0;
/// Below this width the controls sit flush, so the longer Vietnamese source words still fit.
const FLUSH_W: f32 = 460.0;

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
    /// The sources that exist for this camera; there is a chip for each of them.
    pub listed: Listed,
    /// The SD source can be picked: false when the camera is known to have no card.
    pub sd: bool,
    /// What the camera reports about its card: present, absent, or unknown.
    pub sd_card: Option<bool>,
    /// The cloud has recordings to play (a cloud plan, or a matching cloud device).
    pub cloud: bool,
    /// Hover text for the SD chip, such as how the card is reached.
    pub sd_hint: Option<&'a str>,
    /// Days known to have recordings; the calendar puts a dot on each.
    pub recorded: &'a [(i32, u8, u8)],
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

/// Exact width of a `theme::chip(ui, None, label, _)` pill.
fn chip_width(ui: &egui::Ui, label: &str) -> f32 {
    let galley = ui.painter().layout_no_wrap(
        label.to_owned(),
        theme::font(text::BODY_SM),
        theme::palette().text,
    );
    // Mirrors `pad_x = 11.0` inside `theme::chip`.
    (22.0 + galley.size().x).ceil()
}

/// Exact width of a small `theme::icon_text_button` with a leading icon.
fn today_button_width(ui: &egui::Ui, label: &str) -> f32 {
    let galley = ui.painter().layout_no_wrap(
        label.to_owned(),
        theme::font_semibold(text::BODY_SM),
        theme::palette().text,
    );
    // Mirrors `pad_x = 10.0`, `ic_side = 14.0`, and `6.0` icon gap in `theme::icon_text_button`.
    (2.0 * space::S10 + space::S14 + space::S6 + galley.size().x).ceil()
}

/// Draws the header in `rect` and returns what was clicked this frame.
pub fn show(ui: &mut egui::Ui, rect: Rect, input: &HeaderInput<'_>) -> Vec<HeaderAction> {
    let mut actions = Vec::new();
    let p = theme::palette();
    let compact = rect.width() < COMPACT_W;
    let gap = if rect.width() < FLUSH_W {
        0.0
    } else {
        space::XS
    };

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

        // Compute the right-cluster width upfront so both title and tools lay out strictly
        // left to right (matching visual order and Tab focus order).
        let date_text = format_day(input.day);
        let date_w = ui
            .painter()
            .layout_no_wrap(date_text.clone(), theme::font(text::BODY), p.text)
            .size()
            .x;
        let today_label = i18n::playback_today();
        let today_w = if compact {
            size::ICON_BUTTON
        } else {
            today_button_width(ui, today_label)
        };
        let day_w = size::ICON_BUTTON
            + gap
            + calendar::trigger_width(date_w)
            + gap
            + size::ICON_BUTTON
            + (gap + gap)
            + today_w;
        let chips_w = chips(input)
            .map(|(_, label, _)| chip_width(ui, label))
            .reduce(|a, b| a + gap + b)
            .unwrap_or(0.0);
        let close_w = size::BUTTON_H_SM;
        let right_w = day_w + (gap + space::SM) + chips_w + (gap + space::SM) + close_w;

        let right = Rect::from_min_max(
            Pos2::new((inner.right() - right_w).max(inner.left()), inner.top()),
            inner.max,
        );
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
                let avail = ui.available_width().max(0.0);
                if avail > 0.0 {
                    let mut job = egui::text::LayoutJob::simple_singleline(
                        title.clone(),
                        theme::font_semibold(text::TITLE),
                        p.text,
                    );
                    job.wrap = egui::text::TextWrapping::truncate_at_width(avail);
                    let galley = ui.painter().layout_job(job);
                    let elided = galley.elided;
                    let (r, resp) = ui.allocate_exact_size(
                        egui::vec2(galley.size().x.min(avail), galley.size().y),
                        Sense::hover(),
                    );
                    ui.painter().galley(r.min, galley, p.text);
                    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &title));
                    if elided {
                        resp.on_hover_text(&title);
                    }
                }
            },
        );

        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(right)
                .layout(Layout::left_to_right(Align::Center)),
            |ui| {
                ui.spacing_mut().item_spacing.x = gap;
                day_picker(ui, input, &date_text, date_w, compact, &mut actions);
                ui.add_space(space::SM);
                source_chips(ui, input, &mut actions);
                ui.add_space(space::SM);
                let close = theme::close_icon_button(ui, i18n::pb_header_close());
                if close.clicked() {
                    actions.push(HeaderAction::Close);
                }
            },
        );
    });
    actions
}

/// Previous day, the date (it opens the calendar), next day and "Today", left to right.
fn day_picker(
    ui: &mut egui::Ui,
    input: &HeaderInput<'_>,
    date_text: &str,
    date_w: f32,
    compact: bool,
    actions: &mut Vec<HeaderAction>,
) {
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
    calendar::date_picker(ui, input, date_text, date_w, actions);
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
    ui.add_space(ui.spacing().item_spacing.x);
    let on_today = input.day >= input.today;
    let today_label = i18n::playback_today();
    let today = if compact {
        icons::button(ui, Icon::Calendar, today_label, !on_today, false)
    } else {
        theme::icon_text_button(
            ui,
            theme::ButtonKind::Secondary,
            Some(Icon::Calendar),
            today_label,
            true,
            !on_today,
        )
    };
    if today.clicked() {
        let (day, day_start_unix) = shift_day(input.today, 0);
        actions.push(HeaderAction::SelectDay {
            day,
            day_start_unix,
        });
    }
}

/// The chips of the sources that exist, with their labels and whether each can be picked.
fn chips(input: &HeaderInput<'_>) -> impl Iterator<Item = (Source, &'static str, bool)> {
    [
        (input.listed.sd, Source::Sd, i18n::pb_source_sd(), input.sd),
        (
            input.listed.cloud,
            Source::Cloud,
            i18n::pb_source_cloud(),
            input.cloud,
        ),
    ]
    .into_iter()
    .filter_map(|(listed, source, label, available)| listed.then_some((source, label, available)))
}

/// The SD/cloud chips, laid out left to right inside a RadioGroup. A source with no recordings
/// is disabled.
fn source_chips(ui: &mut egui::Ui, input: &HeaderInput<'_>, actions: &mut Vec<HeaderAction>) {
    let group = i18n::pb_source_group();
    ui.scope_builder(
        egui::UiBuilder::new()
            .accessibility_role(egui::Role::RadioGroup)
            .accessibility_label(group),
        |ui| {
            for (source, label, available) in chips(input) {
                let selected = input.source == source;
                let mut resp = ui
                    .add_enabled_ui(available, |ui| theme::chip(ui, None, label, selected))
                    .inner;
                let name = format!("{group}: {label}");
                resp.widget_info(|| {
                    egui::WidgetInfo::selected(egui::Role::RadioButton, available, selected, &name)
                });
                if !available {
                    resp = resp.on_disabled_hover_text(missing_hint(input, source));
                } else if source == Source::Sd
                    && let Some(hint) = input.sd_hint
                {
                    resp = resp.on_hover_text(hint);
                }
                if resp.clicked() && !selected {
                    actions.push(HeaderAction::Source(source));
                }
            }
        },
    );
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{Key, Lang, tr};

    const TODAY: (i32, u8, u8) = (2026, 3, 10);

    fn input(day: (i32, u8, u8), source: Source, sd: bool, cloud: bool) -> HeaderInput<'static> {
        HeaderInput {
            camera: "Gate",
            day,
            today: TODAY,
            source,
            listed: Listed::BOTH,
            sd,
            sd_card: None,
            cloud,
            sd_hint: None,
            recorded: &[],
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
        assert_eq!(HEADER_H, size::POPUP_HEADER_H);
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
        assert!((sd.height() - size::BUTTON_H_SM).abs() < 0.5);
        assert!((today.height() - size::BUTTON_H_SM).abs() < 0.5);
        assert!((close.height() - size::BUTTON_H_SM).abs() < 0.5);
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
    fn a_source_the_camera_does_not_have_gets_no_chip() {
        let mut lan = input(TODAY, Source::Sd, true, false);
        lan.listed = Listed {
            sd: true,
            cloud: false,
        };
        let (_, nodes) = render(&lan, 1280.0, None);
        assert!(node(&nodes, &sd_label()).2);
        assert!(
            nodes.iter().all(|(l, _, _)| *l != cloud_label()),
            "{nodes:?}"
        );

        let mut cloud_only = input(TODAY, Source::Cloud, false, true);
        cloud_only.listed = Listed {
            sd: false,
            cloud: true,
        };
        let (_, nodes) = render(&cloud_only, 1280.0, None);
        assert!(nodes.iter().all(|(l, _, _)| *l != sd_label()), "{nodes:?}");
        assert!(node(&nodes, &cloud_label()).2);
    }

    #[test]
    fn the_close_button_stays_at_the_right_edge_with_one_chip() {
        let mut lan = input(TODAY, Source::Sd, true, false);
        lan.listed = Listed {
            sd: true,
            cloud: false,
        };
        let (_, one) = render(&lan, 1280.0, None);
        let (_, two) = render(&input(TODAY, Source::Sd, true, false), 1280.0, None);
        let close = |n: &[(String, Rect, bool)]| node(n, i18n::pb_header_close()).1.right();
        assert!((close(&one) - close(&two)).abs() < 0.5);
        // The freed room goes to the day picker's side: the picker moves right.
        let today = |n: &[(String, Rect, bool)]| node(n, i18n::playback_today()).1.left();
        assert!(today(&one) > today(&two));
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
            (Key::PbSourceCloud, "Cloud", "Đám mây"),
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

    fn accesskit_nodes(input: &HeaderInput<'_>, width: f32) -> Vec<egui::accesskit::Node> {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        ctx.enable_accesskit();
        let area = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(width, 200.0));
        let header = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(width, HEADER_H));
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(area),
                ..Default::default()
            },
            |ui| {
                let _ = show(ui, header, input);
            },
        );
        out.textures_delta.clear();
        out.platform_output
            .accesskit_update
            .map(|u| u.nodes.into_iter().map(|(_, n)| n).collect())
            .unwrap_or_default()
    }

    fn accesskit_tree_labels(input: &HeaderInput<'_>, width: f32) -> Vec<String> {
        use std::collections::HashMap;
        let ctx = egui::Context::default();
        theme::install(&ctx);
        ctx.enable_accesskit();
        let area = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(width, 200.0));
        let header = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(width, HEADER_H));
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(area),
                ..Default::default()
            },
            |ui| {
                let _ = show(ui, header, input);
            },
        );
        out.textures_delta.clear();
        let Some(u) = out.platform_output.accesskit_update else {
            return Vec::new();
        };
        let Some(tree) = u.tree else {
            return Vec::new();
        };
        let map: HashMap<_, _> = u.nodes.into_iter().collect();
        let mut labels = Vec::new();
        fn walk(
            id: egui::accesskit::NodeId,
            map: &HashMap<egui::accesskit::NodeId, egui::accesskit::Node>,
            out: &mut Vec<String>,
        ) {
            if let Some(n) = map.get(&id) {
                if let Some(l) = n.label() {
                    out.push(l.to_owned());
                }
                for &child in n.children() {
                    walk(child, map, out);
                }
            }
        }
        walk(tree.root, &map, &mut labels);
        labels
    }

    #[test]
    fn tab_order_matches_left_to_right_visual_order() {
        let i = input((2026, 3, 9), Source::Sd, true, true);
        let expected = vec![
            i18n::playback_prev_day().to_owned(),
            i18n::t(Key::PlaybackPickDay).to_owned(),
            i18n::playback_next_day().to_owned(),
            i18n::playback_today().to_owned(),
            sd_label(),
            cloud_label(),
            i18n::pb_header_close().to_owned(),
        ];

        // 1. AccessKit tree order + visual x-order match left-to-right.
        let (_, nodes) = render(&i, 1280.0, None);
        let tree_labels = accesskit_tree_labels(&i, 1280.0);
        let a11y_order: Vec<String> = tree_labels
            .into_iter()
            .filter(|l| expected.contains(l))
            .collect();
        assert_eq!(a11y_order, expected, "AccessKit tree order");
        let xs: Vec<f32> = expected
            .iter()
            .map(|l| node(&nodes, l).1.center().x)
            .collect();
        assert!(xs.windows(2).all(|w| w[0] < w[1]), "left to right: {xs:?}");

        // 2. Pressing Tab steps keyboard focus strictly left-to-right.
        let ctx = egui::Context::default();
        theme::install(&ctx);
        ctx.enable_accesskit();
        let area = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1280.0, 200.0));
        let header = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1280.0, HEADER_H));
        let step = |events: Vec<egui::Event>| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(area),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let _ = show(ui, header, &i);
                },
            );
            out.textures_delta.clear();
        };
        step(vec![]);
        let tab_event = |pressed: bool| egui::Event::Key {
            key: egui::Key::Tab,
            physical_key: Some(egui::Key::Tab),
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let mut visited = Vec::new();
        for _ in 0..expected.len() {
            step(vec![tab_event(true), tab_event(false)]);
            step(vec![]);
            let focused = ctx
                .memory(|m| m.focused())
                .and_then(|id| ctx.read_response(id))
                .map(|r| r.rect)
                .expect("a control holds keyboard focus");
            let label = nodes
                .iter()
                .find(|(l, r, _)| {
                    expected.contains(l) && (r.center() - focused.center()).length() < 1.0
                })
                .map(|(l, _, _)| l.clone())
                .unwrap_or_else(|| {
                    panic!("focused rect {focused:?} did not match any control in {nodes:?}")
                });
            visited.push(label);
        }
        assert_eq!(visited, expected, "Tab focus sequence");
    }

    #[test]
    fn every_interactive_control_meets_minimum_hit_target() {
        let i = input((2026, 3, 9), Source::Sd, true, true);
        for width in [520.0, 1280.0] {
            let (_, nodes) = render(&i, width, None);
            for label in [
                i18n::playback_prev_day().to_owned(),
                i18n::t(Key::PlaybackPickDay).to_owned(),
                i18n::playback_next_day().to_owned(),
                i18n::playback_today().to_owned(),
                sd_label(),
                cloud_label(),
                i18n::pb_header_close().to_owned(),
            ] {
                let r = node(&nodes, &label).1;
                assert!(
                    r.width() >= 28.0 && r.height() >= 28.0,
                    "width={width} {label}: {r:?} is smaller than 28x28"
                );
            }
        }
    }

    #[test]
    fn source_chips_expose_radio_group_and_toggled_state_in_accesskit() {
        use egui::accesskit::{Role, Toggled};

        let both = input((2026, 3, 9), Source::Sd, true, true);
        let nodes = accesskit_nodes(&both, 1280.0);
        let groups: Vec<_> = nodes
            .iter()
            .filter(|n| n.role() == Role::RadioGroup)
            .collect();
        assert_eq!(groups.len(), 1, "one RadioGroup for source chips");
        assert_eq!(groups[0].label(), Some(i18n::pb_source_group()));

        let radios: Vec<_> = nodes
            .iter()
            .filter(|n| n.role() == Role::RadioButton)
            .collect();
        assert_eq!(radios.len(), 2, "SD and Cloud radio buttons");
        let sd = radios
            .iter()
            .find(|n| n.label() == Some(sd_label().as_str()))
            .expect("SD radio button");
        let cloud = radios
            .iter()
            .find(|n| n.label() == Some(cloud_label().as_str()))
            .expect("Cloud radio button");
        assert_eq!(sd.toggled(), Some(Toggled::True));
        assert_eq!(cloud.toggled(), Some(Toggled::False));
        assert!(!sd.is_disabled());
        assert!(!cloud.is_disabled());

        // Disabled SD chip: Role::RadioButton, is_disabled == true, Toggled::False, height 28, no click action.
        let cloud_only = input((2026, 3, 9), Source::Cloud, false, true);
        let nodes = accesskit_nodes(&cloud_only, 1280.0);
        let sd_off = nodes
            .iter()
            .find(|n| n.role() == Role::RadioButton && n.label() == Some(sd_label().as_str()))
            .expect("disabled SD radio button");
        assert!(sd_off.is_disabled(), "disabled chip reports is_disabled");
        assert_eq!(sd_off.toggled(), Some(Toggled::False));
        let b = sd_off.bounds().expect("bounds");
        assert!(((b.y1 - b.y0) as f32 - size::BUTTON_H_SM).abs() < 0.5);
        let (a, _) = render(&cloud_only, 1280.0, Some(&sd_label()));
        assert!(
            a.is_empty(),
            "clicking disabled chip fires no action: {a:?}"
        );
    }

    fn visit_text_galley(shape: &egui::Shape, f: &mut impl FnMut(&egui::Galley)) {
        match shape {
            egui::Shape::Text(t) => f(&t.galley),
            egui::Shape::Vec(v) => v.iter().for_each(|s| visit_text_galley(s, f)),
            _ => {}
        }
    }

    #[test]
    fn a_truncated_title_shows_in_full_in_its_tooltip() {
        let long = "Front garden camera with the very long name that cannot fit in header";
        let mut i = input((2026, 3, 9), Source::Sd, true, true);
        i.camera = long;
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let width = 520.0;
        let area = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(800.0, 200.0));
        let header = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(width, HEADER_H));
        let run = |time: f64, events: Vec<egui::Event>| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(area),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let _ = show(ui, header, &i);
                },
            );
            out.textures_delta.clear();
            out
        };
        let painted = |out: &egui::FullOutput| {
            let mut n = 0;
            for s in &out.shapes {
                visit_text_galley(&s.shape, &mut |g| n += usize::from(g.text() == long));
            }
            n
        };
        for idx in 0..3 {
            run(f64::from(idx) * 0.1, vec![]);
        }
        let baseline = run(0.3, vec![]);
        let plain = painted(&baseline);
        assert_eq!(plain, 1, "the title is painted once, elided, without hover");
        // Verify the title uses semibold TITLE font and is elided.
        let mut saw_semibold_elided = false;
        for s in &baseline.shapes {
            visit_text_galley(&s.shape, &mut |g| {
                if g.text() == long
                    && g.elided
                    && g.job
                        .sections
                        .first()
                        .is_some_and(|sec| sec.format.font_id == theme::font_semibold(text::TITLE))
                {
                    saw_semibold_elided = true;
                }
            });
        }
        assert!(
            saw_semibold_elided,
            "title must use theme::font_semibold(text::TITLE) and elide"
        );
        // Hover over the title text region (after padding + 16px playback icon).
        let pos = egui::pos2(60.0, HEADER_H / 2.0);
        let mut best = plain;
        run(0.4, vec![egui::Event::PointerMoved(pos)]);
        for n in 1..=10 {
            best = best.max(painted(&run(0.4 + 0.2 * f64::from(n), vec![])));
        }
        assert!(best >= 2, "hovering the elided title shows it in full");
    }

    #[test]
    fn truncated_title_exposes_full_label_in_accesskit_and_hover_tooltip() {
        use egui::accesskit::Role;

        let long = "Front garden camera with the very long name that cannot fit in header";
        for (width, expected_title) in [
            (520.0_f32, long.to_owned()),
            (800.0_f32, i18n::pb_header_title(long)),
        ] {
            let mut i = input((2026, 3, 9), Source::Sd, true, true);
            i.camera = long;
            let ctx = egui::Context::default();
            theme::install(&ctx);
            ctx.enable_accesskit();
            let area =
                Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(width.max(800.0), 200.0));
            let header = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(width, HEADER_H));
            let run = |time: f64, events: Vec<egui::Event>| {
                let mut out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(area),
                        time: Some(time),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        let _ = show(ui, header, &i);
                    },
                );
                out.textures_delta.clear();
                out
            };
            let painted = |out: &egui::FullOutput| {
                let mut n = 0;
                for s in &out.shapes {
                    visit_text_galley(&s.shape, &mut |g| {
                        n += usize::from(g.text() == expected_title);
                    });
                }
                n
            };

            for idx in 0..3 {
                run(f64::from(idx) * 0.1, vec![]);
            }
            let baseline = run(0.3, vec![]);

            // Confirm the title visually truncates at this width.
            let mut saw_elided = false;
            for s in &baseline.shapes {
                visit_text_galley(&s.shape, &mut |g| {
                    if g.text() == expected_title && g.elided {
                        saw_elided = true;
                    }
                });
            }
            assert!(
                saw_elided,
                "width={width}: expected title {expected_title:?} to be visually elided"
            );

            // Confirm AccessKit exposes a Role::Label node with the full untruncated title.
            // (egui stores the text of a `Role::Label` in `node.value()`, matching `egui::Label`.)
            let update = baseline
                .platform_output
                .accesskit_update
                .as_ref()
                .expect("accesskit update");
            let title_node = update
                .nodes
                .iter()
                .map(|(_, n)| n)
                .find(|n| n.role() == Role::Label && n.value() == Some(expected_title.as_str()))
                .unwrap_or_else(|| {
                    let labels: Vec<_> = update
                        .nodes
                        .iter()
                        .filter_map(|(_, n)| {
                            Some((n.role(), n.label().or_else(|| n.value())?))
                        })
                        .collect();
                    panic!(
                        "width={width}: expected Role::Label with full title {expected_title:?}, got {labels:?}"
                    );
                });
            assert!(!title_node.is_disabled());
            let bounds = title_node.bounds().expect("title node bounds");
            let title_rect = Rect::from_min_max(
                egui::pos2(bounds.x0 as f32, bounds.y0 as f32),
                egui::pos2(bounds.x1 as f32, bounds.y1 as f32),
            );

            // Confirm pointer hover over the elided title still shows the full tooltip.
            let plain = painted(&baseline);
            assert_eq!(plain, 1, "width={width}: title painted once without hover");
            let mut best = plain;
            run(0.4, vec![egui::Event::PointerMoved(title_rect.center())]);
            for n in 1..=10 {
                best = best.max(painted(&run(0.4 + 0.2 * f64::from(n), vec![])));
            }
            assert!(
                best >= 2,
                "width={width}: hovering the elided title must still show the full tooltip"
            );
        }
    }

    #[test]
    fn narrow_widths_fit_all_controls_without_overlap() {
        let i = input((2026, 3, 9), Source::Cloud, true, true);
        let labels = [
            i18n::playback_prev_day().to_owned(),
            i18n::playback_next_day().to_owned(),
            i18n::playback_today().to_owned(),
            sd_label(),
            cloud_label(),
            i18n::pb_header_close().to_owned(),
        ];
        for width in [400.0, 520.0, 1280.0] {
            let (_, nodes) = render(&i, width, None);
            let rects: Vec<Rect> = labels.iter().map(|l| node(&nodes, l).1).collect();
            for (l, r) in labels.iter().zip(&rects) {
                assert!(
                    r.left() >= 0.0
                        && r.right() <= width
                        && r.top() >= 0.0
                        && r.bottom() <= HEADER_H,
                    "width={width} {l} out of bounds: {r:?}"
                );
            }
            for pair in rects.windows(2) {
                assert!(
                    pair[0].right() <= pair[1].left() + 0.5,
                    "width={width} controls overlap: {:?} vs {:?}",
                    pair[0],
                    pair[1]
                );
            }
        }
    }
}
