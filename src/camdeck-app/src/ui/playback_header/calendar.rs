//! The month calendar behind the date in the playback header (audit UX-38). The date is a
//! button; it opens a month grid where a day is one click away, and a dot marks the days that
//! are known to have recordings.
//!
//! There is no month-wide list of recorded days: a camera answers for one day at a time. So the
//! dots mark only the days opened on this screen that had recordings ([`note_recorded`]), and
//! the popup says so. Days that were not opened have no dot, which does not mean they are empty.

use std::collections::BTreeSet;

use camdeck_core::ids::DeviceId;
use eframe::egui::{self, CornerRadius, Pos2, Rect, Sense, Stroke};
use time::{Date, Month};

use super::{HeaderAction, HeaderInput};
use crate::i18n::{self, Key};
use crate::ui::icons::{self, Icon};
use crate::ui::menu;
use crate::ui::playback::{format_day, shift_day};
use crate::ui::theme::{self, radius, size, space, text};

type Day = (i32, u8, u8);

/// A day cell: the smallest click area of any control (owner D4).
const CELL: f32 = size::MIN_HIT;
const GAP: f32 = space::XXS;
/// Seven cells and the gaps between them.
const GRID_W: f32 = 7.0 * CELL + 6.0 * GAP;
const DOT_RADIUS: f32 = 2.0;
const CHEVRON: f32 = 12.0;

const WEEKDAYS: [Key; 7] = [
    Key::WeekdayMon,
    Key::WeekdayTue,
    Key::WeekdayWed,
    Key::WeekdayThu,
    Key::WeekdayFri,
    Key::WeekdaySat,
    Key::WeekdaySun,
];

/// The month on show, `month` in `1..=12`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct MonthView {
    year: i32,
    month: u8,
}

impl MonthView {
    fn of(day: Day) -> Self {
        Self {
            year: day.0,
            month: day.1.clamp(1, 12),
        }
    }

    fn prev(self) -> Self {
        match self.month {
            1 => Self {
                year: self.year.saturating_sub(1),
                month: 12,
            },
            m => Self {
                month: m - 1,
                ..self
            },
        }
    }

    fn next(self) -> Self {
        match self.month {
            12 => Self {
                year: self.year.saturating_add(1),
                month: 1,
            },
            m => Self {
                month: m + 1,
                ..self
            },
        }
    }

    /// Whether the month is after the one of `today`: nothing in it can have been recorded.
    fn is_after(self, today: Day) -> bool {
        (self.year, self.month) > (today.0, today.1)
    }

    fn as_time(self) -> Month {
        Month::try_from(self.month).unwrap_or(Month::January)
    }

    fn len(self) -> u8 {
        time::util::days_in_month(self.as_time(), self.year)
    }

    /// Empty cells before the 1st, with Monday first.
    fn lead(self) -> usize {
        Date::from_calendar_date(self.year, self.as_time(), 1)
            .map_or(0, |d| usize::from(d.weekday().number_days_from_monday()))
    }

    /// The month as weeks of seven cells, `None` outside the month.
    fn weeks(self) -> Vec<[Option<u8>; 7]> {
        let (lead, len) = (self.lead(), usize::from(self.len()));
        (0..(lead + len).div_ceil(7))
            .map(|week| {
                std::array::from_fn(|col| {
                    let day = (week * 7 + col + 1).checked_sub(lead)?;
                    u8::try_from(day)
                        .ok()
                        .filter(|d| (1..=self.len()).contains(d))
                })
            })
            .collect()
    }

    fn label(self) -> String {
        i18n::month_text(i18n::current(), self.year, self.month)
    }
}

fn recorded_id(device: &DeviceId) -> egui::Id {
    egui::Id::unique(("playback_recorded_days", device))
}

/// Remembers that `day` had recordings, so the calendar can mark it.
pub fn note_recorded(ctx: &egui::Context, device: &DeviceId, day: Day) {
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<BTreeSet<Day>>(recorded_id(device))
            .insert(day);
    });
}

/// The days of this camera known to have recordings, oldest first.
pub fn recorded_days(ctx: &egui::Context, device: &DeviceId) -> Vec<Day> {
    ctx.data(|d| d.get_temp::<BTreeSet<Day>>(recorded_id(device)))
        .map(|days| days.into_iter().collect())
        .unwrap_or_default()
}

/// The width of the date button for a date label `date_w` wide.
pub fn trigger_width(date_w: f32) -> f32 {
    space::SM + date_w + space::XS + CHEVRON + space::SM
}

/// The date as a button that opens the month calendar; a picked day goes to `actions`.
pub fn date_picker(
    ui: &mut egui::Ui,
    input: &HeaderInput<'_>,
    date_text: &str,
    date_w: f32,
    actions: &mut Vec<HeaderAction>,
) {
    let popup_id = ui.make_persistent_id("playback_calendar");
    let was_open = egui::Popup::is_id_open(ui.ctx(), popup_id);
    let trigger = trigger(ui, date_text, date_w, was_open);
    let month_id = popup_id.with("month");
    let picked = menu::anchored_wide(&trigger, popup_id, GRID_W, |ui| {
        // Opening starts on the month of the day on screen.
        let shown = if was_open {
            ui.data(|d| d.get_temp(month_id))
        } else {
            None
        };
        let mut month = shown.unwrap_or_else(|| MonthView::of(input.day));
        let picked = month_grid(ui, &mut month, input);
        ui.data_mut(|d| d.insert_temp(month_id, month));
        if picked.is_some() {
            ui.close();
        }
        picked
    });
    if let Some(day) = picked.flatten() {
        let (day, day_start_unix) = shift_day(day, 0);
        actions.push(HeaderAction::SelectDay {
            day,
            day_start_unix,
        });
        trigger.request_focus();
    }
}

/// The date and a chevron, as one button.
fn trigger(ui: &mut egui::Ui, date_text: &str, date_w: f32, open: bool) -> egui::Response {
    let p = theme::palette();
    let (rect, resp) = ui.allocate_exact_size(
        egui::vec2(trigger_width(date_w), size::ICON_BUTTON),
        Sense::click(),
    );
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Button, true, i18n::t(Key::PlaybackPickDay))
    });
    ui.ctx()
        .accesskit_node_builder(resp.id, |node| node.set_value(date_text));
    if ui.is_rect_visible(rect) {
        let fill = if open || resp.is_pointer_button_down_on() {
            Some(p.bg_active)
        } else if resp.hovered() {
            Some(p.bg_hover)
        } else {
            None
        };
        if let Some(fill) = fill {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(radius::MD), fill);
        }
        let galley =
            ui.painter()
                .layout_no_wrap(date_text.to_owned(), theme::font(text::BODY), p.text);
        let at = Pos2::new(
            rect.left() + space::SM,
            rect.center().y - galley.size().y / 2.0,
        );
        ui.painter().galley(at, galley, p.text);
        let chevron = Rect::from_center_size(
            Pos2::new(rect.right() - space::SM - CHEVRON / 2.0, rect.center().y),
            egui::vec2(CHEVRON, CHEVRON),
        );
        icons::paint(ui.painter(), chevron, Icon::ChevronDown, p.text_muted);
    }
    resp.on_hover_text(i18n::t(Key::PlaybackPickDay))
}

/// The month header, the weekdays, the weeks and the note; returns the day that was clicked.
fn month_grid(ui: &mut egui::Ui, month: &mut MonthView, input: &HeaderInput<'_>) -> Option<Day> {
    let p = theme::palette();
    ui.spacing_mut().item_spacing = egui::vec2(GAP, GAP);
    ui.horizontal(|ui| {
        let prev = icons::button(
            ui,
            Icon::ChevronLeft,
            i18n::t(Key::PlaybackMonthPrev),
            true,
            false,
        );
        if prev.clicked() {
            *month = month.prev();
        }
        let label_w = GRID_W - 2.0 * size::ICON_BUTTON - 2.0 * GAP;
        ui.add_sized(
            [label_w, size::ICON_BUTTON],
            egui::Label::new(
                egui::RichText::new(month.label())
                    .font(theme::font_semibold(text::BODY))
                    .color(p.text),
            ),
        );
        let next = icons::button(
            ui,
            Icon::ChevronRight,
            i18n::t(Key::PlaybackMonthNext),
            !month.next().is_after(input.today),
            false,
        );
        if next.clicked() {
            *month = month.next();
        }
    });
    ui.horizontal(|ui| {
        for key in WEEKDAYS {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(CELL, CELL * 0.75), Sense::hover());
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                i18n::t(key),
                theme::font(text::CAPTION),
                p.text_muted,
            );
        }
    });
    let mut picked = None;
    for week in month.weeks() {
        ui.horizontal(|ui| {
            for cell in week {
                match cell {
                    Some(d) => {
                        let day = (month.year, month.month, d);
                        if day_cell(ui, day, input).clicked() {
                            picked = Some(day);
                        }
                    }
                    None => {
                        ui.allocate_exact_size(egui::vec2(CELL, CELL), Sense::hover());
                    }
                }
            }
        });
    }
    ui.add_space(space::XS);
    ui.add(
        egui::Label::new(
            egui::RichText::new(i18n::t(Key::PlaybackCalendarNote))
                .font(theme::font(text::CAPTION))
                .color(p.text_muted),
        )
        .wrap_mode(egui::TextWrapMode::Wrap),
    );
    picked
}

/// One day: its number, a ring for today, a fill for the day on screen and a dot when it is
/// known to have recordings. A day after today cannot be picked.
fn day_cell(ui: &mut egui::Ui, day: Day, input: &HeaderInput<'_>) -> egui::Response {
    let p = theme::palette();
    let (selected, today) = (day == input.day, day == input.today);
    let recorded = input.recorded.contains(&day);
    let enabled = day <= input.today;
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(CELL, CELL), sense);
    let label = format_day(day);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, &label));
    if recorded {
        ui.ctx().accesskit_node_builder(resp.id, |node| {
            node.set_description(i18n::t(Key::PlaybackDayHasRecordings));
        });
    }
    if ui.is_rect_visible(rect) {
        let corner = CornerRadius::same(radius::MD);
        let on_fill = selected;
        if selected {
            ui.painter().rect_filled(rect, corner, p.accent_fill);
        } else if enabled && resp.hovered() {
            ui.painter().rect_filled(rect, corner, p.bg_hover);
        }
        if today {
            ui.painter().rect_stroke(
                rect,
                corner,
                Stroke::new(1.0, p.accent),
                egui::StrokeKind::Inside,
            );
        }
        let ink = match (on_fill, enabled) {
            (true, _) => p.on_accent,
            (false, true) => p.text,
            (false, false) => p.text_faint,
        };
        ui.painter().text(
            Pos2::new(rect.center().x, rect.center().y - 1.0),
            egui::Align2::CENTER_CENTER,
            day.2.to_string(),
            theme::font(text::BODY_SM),
            ink,
        );
        if recorded {
            let dot = if on_fill { p.on_accent } else { p.accent };
            ui.painter().circle_filled(
                Pos2::new(rect.center().x, rect.bottom() - 5.0),
                DOT_RADIUS,
                dot,
            );
        }
    }
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    fn month(year: i32, month: u8) -> MonthView {
        MonthView { year, month }
    }

    #[test]
    fn months_have_their_real_length() {
        assert_eq!(month(2026, 12).len(), 31);
        assert_eq!(month(2026, 11).len(), 30);
        assert_eq!(month(2026, 2).len(), 28);
        assert_eq!(month(2028, 2).len(), 29);
    }

    #[test]
    fn weeks_start_on_monday() {
        // 1 December 2026 is a Tuesday.
        let weeks = month(2026, 12).weeks();
        assert_eq!(
            weeks[0],
            [None, Some(1), Some(2), Some(3), Some(4), Some(5), Some(6)]
        );
        // 1 June 2026 is a Monday: no empty cell before it.
        assert_eq!(month(2026, 6).weeks()[0][0], Some(1));
        // 1 March 2026 is a Sunday: six empty cells before it.
        assert_eq!(
            month(2026, 3).weeks()[0],
            [None, None, None, None, None, None, Some(1)]
        );
    }

    #[test]
    fn every_day_of_the_month_is_on_the_grid_once() {
        for (y, m) in [(2026, 12), (2026, 2), (2028, 2), (2026, 3), (2026, 6)] {
            let v = month(y, m);
            let days: Vec<u8> = v.weeks().into_iter().flatten().flatten().collect();
            assert_eq!(days, (1..=v.len()).collect::<Vec<_>>(), "{y}-{m}");
            assert!(v.weeks().iter().all(|w| w.len() == 7));
        }
    }

    #[test]
    fn a_month_that_fits_four_weeks_takes_four_rows() {
        // February 2027 starts on a Monday and has 28 days.
        assert_eq!(month(2027, 2).weeks().len(), 4);
        // A 31-day month starting on a Saturday needs six.
        assert_eq!(month(2026, 8).weeks().len(), 6);
    }

    #[test]
    fn months_step_across_the_year() {
        assert_eq!(month(2026, 1).prev(), month(2025, 12));
        assert_eq!(month(2026, 12).next(), month(2027, 1));
        assert_eq!(month(2026, 5).prev(), month(2026, 4));
        assert_eq!(month(2026, 5).next(), month(2026, 6));
    }

    #[test]
    fn the_calendar_does_not_go_past_the_month_of_today() {
        let today = (2026, 12, 9);
        assert!(!month(2026, 12).is_after(today));
        assert!(month(2027, 1).is_after(today));
        assert!(!month(2025, 12).is_after(today));
        assert!(month(2026, 12).next().is_after(today));
        assert!(!month(2026, 11).next().is_after(today));
    }

    #[test]
    fn the_month_label_follows_the_language() {
        i18n::set_lang(i18n::Lang::Vi);
        assert_eq!(month(2026, 12).label(), "12/2026");
        assert_eq!(month(2026, 3).label(), "03/2026");
        i18n::set_lang(i18n::Lang::En);
        assert_eq!(month(2026, 12).label(), "Dec 2026");
        assert_eq!(month(2026, 3).label(), "Mar 2026");
        i18n::set_lang(i18n::Lang::Vi);
    }

    #[test]
    fn a_day_outside_a_month_is_clamped_not_a_panic() {
        assert_eq!(MonthView::of((2026, 0, 5)).month, 1);
        assert_eq!(MonthView::of((2026, 99, 5)).month, 12);
    }

    const TODAY: Day = (2026, 12, 9);

    fn input<'a>(day: Day, recorded: &'a [Day]) -> HeaderInput<'a> {
        HeaderInput {
            camera: "Gate",
            day,
            today: TODAY,
            source: super::super::Source::Sd,
            listed: super::super::Listed::BOTH,
            sd: true,
            sd_card: None,
            cloud: false,
            sd_hint: None,
            recorded,
        }
    }

    /// A node of the AccessKit tree: label, description, bounds, enabled.
    type Node = (String, Option<String>, Rect, bool);

    /// Runs the header over `frames` frames; each entry is that frame's events. Returns the
    /// actions of all frames and the labelled nodes of the last one.
    fn run(input: &HeaderInput<'_>, frames: &[Vec<egui::Event>]) -> (Vec<HeaderAction>, Vec<Node>) {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        ctx.enable_accesskit();
        let area = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1280.0, 600.0));
        let header = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1280.0, 52.0));
        let (mut actions, mut nodes) = (Vec::new(), Vec::new());
        for events in frames {
            let raw = egui::RawInput {
                screen_rect: Some(area),
                events: events.clone(),
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw, |ui| {
                actions.extend(super::super::show(ui, header, input))
            });
            out.textures_delta.clear();
            nodes = out
                .platform_output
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
                            let label = n.label()?.to_owned();
                            Some((
                                label,
                                n.description().map(str::to_owned),
                                r,
                                !n.is_disabled(),
                            ))
                        })
                        .collect()
                })
                .unwrap_or_default();
        }
        (actions, nodes)
    }

    fn click(at: Pos2) -> [Vec<egui::Event>; 2] {
        [true, false].map(|pressed| {
            vec![
                egui::Event::PointerMoved(at),
                egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]
        })
    }

    fn find<'a>(nodes: &'a [Node], label: &str) -> &'a Node {
        nodes
            .iter()
            .find(|n| n.0 == label)
            .unwrap_or_else(|| panic!("no node {label:?} in {nodes:?}"))
    }

    /// Opens the calendar with a click on the date, then runs `then` frames more.
    fn open_then(
        input: &HeaderInput<'_>,
        then: impl FnOnce(&[Node]) -> Vec<Vec<egui::Event>>,
    ) -> (Vec<HeaderAction>, Vec<Node>) {
        let (_, closed) = run(input, &[vec![]]);
        let trigger = find(&closed, i18n::t(Key::PlaybackPickDay)).2;
        let mut frames: Vec<Vec<egui::Event>> = vec![vec![]];
        frames.extend(click(trigger.center()));
        frames.push(vec![]);
        frames.push(vec![]);
        let (_, open) = run(input, &frames);
        let mut more = then(&open);
        frames.append(&mut more);
        run(input, &frames)
    }

    #[test]
    fn the_date_opens_a_month_with_every_day_as_a_button() {
        let i = input((2026, 12, 5), &[]);
        let (_, nodes) = open_then(&i, |_| vec![]);
        for d in 1..=31 {
            find(&nodes, &format_day((2026, 12, d)));
        }
        assert!(nodes.iter().all(|n| n.0 != format_day((2026, 11, 30))));
        let cell = find(&nodes, &format_day((2026, 12, 1))).2;
        assert!(cell.width() >= size::MIN_HIT - 0.5 && cell.height() >= size::MIN_HIT - 0.5);
    }

    #[test]
    fn a_picked_day_selects_it_and_closes_the_calendar() {
        let i = input((2026, 12, 5), &[]);
        let (actions, nodes) = open_then(&i, |open| {
            let cell = find(open, &format_day((2026, 12, 2))).2;
            let mut frames = click(cell.center()).to_vec();
            frames.push(vec![]);
            frames
        });
        let (day, start) = shift_day((2026, 12, 2), 0);
        assert_eq!(
            actions,
            vec![HeaderAction::SelectDay {
                day,
                day_start_unix: start
            }]
        );
        assert_eq!(day, (2026, 12, 2));
        assert!(
            nodes.iter().all(|n| n.0 != format_day((2026, 12, 1))),
            "closed"
        );
    }

    #[test]
    fn days_after_today_cannot_be_picked() {
        let i = input((2026, 12, 5), &[]);
        let (actions, nodes) = open_then(&i, |open| {
            assert!(find(open, &format_day(TODAY)).3);
            assert!(!find(open, &format_day((2026, 12, 10))).3);
            let cell = find(open, &format_day((2026, 12, 10))).2;
            click(cell.center()).to_vec()
        });
        assert!(actions.is_empty(), "{actions:?}");
        assert!(
            !find(&nodes, i18n::t(Key::PlaybackMonthNext)).3,
            "no month after today's"
        );
    }

    #[test]
    fn the_month_buttons_page_through_months() {
        let i = input((2026, 12, 5), &[]);
        let (_, nodes) = open_then(&i, |open| {
            let prev = find(open, i18n::t(Key::PlaybackMonthPrev)).2;
            click(prev.center()).to_vec()
        });
        find(&nodes, &format_day((2026, 11, 30)));
        assert!(nodes.iter().all(|n| n.0 != format_day((2026, 12, 1))));
        assert!(find(&nodes, i18n::t(Key::PlaybackMonthNext)).3);
    }

    #[test]
    fn a_recorded_day_says_so_and_others_do_not() {
        let recorded = [(2026, 12, 3)];
        let i = input((2026, 12, 5), &recorded);
        let (_, nodes) = open_then(&i, |_| vec![]);
        let with = find(&nodes, &format_day((2026, 12, 3)));
        assert_eq!(
            with.1.as_deref(),
            Some(i18n::t(Key::PlaybackDayHasRecordings))
        );
        assert_eq!(find(&nodes, &format_day((2026, 12, 4))).1, None);
    }

    #[test]
    fn noted_days_are_kept_per_camera() {
        let ctx = egui::Context::default();
        let (a, b) = (DeviceId::lan("a"), DeviceId::lan("b"));
        assert!(recorded_days(&ctx, &a).is_empty());
        note_recorded(&ctx, &a, (2026, 12, 8));
        note_recorded(&ctx, &a, (2026, 12, 2));
        note_recorded(&ctx, &a, (2026, 12, 8));
        assert_eq!(recorded_days(&ctx, &a), vec![(2026, 12, 2), (2026, 12, 8)]);
        assert!(recorded_days(&ctx, &b).is_empty());
    }
}
