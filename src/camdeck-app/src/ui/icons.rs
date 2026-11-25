//! Owner: V2 UI. Vector icons painted with the egui painter.
//!
//! No icon font and no Unicode glyphs: every icon is a few strokes on a 16-unit grid,
//! scaled to the rect it is painted in. Costs nothing at startup and nothing in RAM.

use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke};

use super::theme::{self, Palette, radius, size};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Grid(u8),
    ChevronLeft,
    ChevronRight,
    ChevronUp,
    ChevronDown,
    Camera,
    Record,
    Playback,
    Plus,
    Minus,
    Gear,
    Fullscreen,
    ExitFullscreen,
    Sidebar,
    Link,
    Import,
    Lock,
    Refresh,
    Warning,
    CloudOff,
    Video,
    Close,
    Speaker,
    SpeakerMuted,
    /// Three dots: the tile overflow menu.
    More,
    /// Bell: notification centre toggle.
    Bell,
    /// Pencil: rename a preset.
    Edit,
    /// Trash can: delete a preset.
    Trash,
    /// Frameless window caption controls.
    WindowMinimize,
    WindowMaximize,
    WindowRestore,
    /// Microphone: push-to-talk.
    Mic,
    /// Crossed-out eye: privacy mode.
    EyeOff,
    /// Crosshair: auto tracking.
    Tracking,
    /// Beacon with rays: siren.
    Siren,
    /// Light bulb: alarm light.
    Bulb,
    /// Two mirrored triangles: flip the picture.
    Flip,
    /// Filled dot in a ring: the status LED.
    Led,
}

pub fn paint(painter: &egui::Painter, rect: Rect, icon: Icon, fg: Color32) {
    let side = rect.width().min(rect.height());
    let s = side / 16.0;
    let o = rect.center() - egui::vec2(8.0 * s, 8.0 * s);
    let p = |x: f32, y: f32| Pos2::new(o.x + x * s, o.y + y * s);
    let w = (1.5 * s).max(1.25);
    let st = Stroke::new(w, fg);
    let line = |pts: &[(f32, f32)]| {
        painter.add(egui::Shape::line(
            pts.iter().map(|&(x, y)| p(x, y)).collect(),
            st,
        ));
    };
    match icon {
        Icon::Grid(n) => {
            let cells = match n {
                1 => 1,
                4 => 2,
                9 => 3,
                _ => 4,
            };
            let gap = if cells == 4 { 1.0 } else { 1.5 };
            let cell = (13.0 - gap * (cells as f32 - 1.0)) / cells as f32;
            for r in 0..cells {
                for c in 0..cells {
                    let x = 1.5 + c as f32 * (cell + gap);
                    let y = 1.5 + r as f32 * (cell + gap);
                    painter.rect_filled(Rect::from_min_max(p(x, y), p(x + cell, y + cell)), s, fg);
                }
            }
        }
        Icon::ChevronLeft => line(&[(10.0, 3.5), (5.5, 8.0), (10.0, 12.5)]),
        Icon::ChevronRight => line(&[(6.0, 3.5), (10.5, 8.0), (6.0, 12.5)]),
        Icon::ChevronUp => line(&[(3.5, 10.0), (8.0, 5.5), (12.5, 10.0)]),
        Icon::ChevronDown => line(&[(3.5, 6.0), (8.0, 10.5), (12.5, 6.0)]),
        Icon::Camera => {
            painter.rect_stroke(
                Rect::from_min_max(p(1.5, 4.5), p(14.5, 13.5)),
                2.0 * s,
                st,
                egui::StrokeKind::Middle,
            );
            line(&[(5.5, 4.5), (6.5, 2.5), (9.5, 2.5), (10.5, 4.5)]);
            painter.circle_stroke(p(8.0, 9.0), 2.5 * s, st);
        }
        Icon::Record => {
            painter.circle_stroke(p(8.0, 8.0), 6.0 * s, st);
            painter.circle_filled(p(8.0, 8.0), 3.0 * s, fg);
        }
        Icon::Playback => {
            // A clock face with a back arrow: "play back recordings".
            painter.circle_stroke(p(8.0, 8.0), 6.0 * s, st);
            line(&[(8.0, 4.5), (8.0, 8.0), (10.5, 9.5)]);
        }
        Icon::Plus => {
            line(&[(8.0, 2.5), (8.0, 13.5)]);
            line(&[(2.5, 8.0), (13.5, 8.0)]);
        }
        Icon::Minus => line(&[(2.5, 8.0), (13.5, 8.0)]),
        Icon::Gear => {
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::FRAC_PI_4;
                let (sin, cos) = a.sin_cos();
                line(&[
                    (8.0 + cos * 4.5, 8.0 + sin * 4.5),
                    (8.0 + cos * 6.8, 8.0 + sin * 6.8),
                ]);
            }
            painter.circle_stroke(p(8.0, 8.0), 4.5 * s, st);
            painter.circle_stroke(p(8.0, 8.0), 1.8 * s, st);
        }
        Icon::Fullscreen => {
            line(&[(2.0, 6.0), (2.0, 2.0), (6.0, 2.0)]);
            line(&[(10.0, 2.0), (14.0, 2.0), (14.0, 6.0)]);
            line(&[(14.0, 10.0), (14.0, 14.0), (10.0, 14.0)]);
            line(&[(6.0, 14.0), (2.0, 14.0), (2.0, 10.0)]);
        }
        Icon::ExitFullscreen => {
            line(&[(2.0, 6.0), (6.0, 6.0), (6.0, 2.0)]);
            line(&[(10.0, 2.0), (10.0, 6.0), (14.0, 6.0)]);
            line(&[(14.0, 10.0), (10.0, 10.0), (10.0, 14.0)]);
            line(&[(6.0, 14.0), (6.0, 10.0), (2.0, 10.0)]);
        }
        Icon::Sidebar => {
            painter.rect_stroke(
                Rect::from_min_max(p(1.5, 2.5), p(14.5, 13.5)),
                2.0 * s,
                st,
                egui::StrokeKind::Middle,
            );
            line(&[(6.0, 2.5), (6.0, 13.5)]);
        }
        Icon::Link => {
            // Two linked nodes: a bridge.
            painter.circle_stroke(p(4.0, 11.5), 2.5 * s, st);
            painter.circle_stroke(p(12.0, 4.5), 2.5 * s, st);
            line(&[(5.8, 9.7), (10.2, 6.3)]);
        }
        Icon::Import => {
            line(&[(8.0, 1.5), (8.0, 9.5)]);
            line(&[(4.5, 6.5), (8.0, 10.0), (11.5, 6.5)]);
            line(&[(2.0, 10.5), (2.0, 14.0), (14.0, 14.0), (14.0, 10.5)]);
        }
        Icon::Lock => {
            painter.rect_stroke(
                Rect::from_min_max(p(3.0, 7.0), p(13.0, 14.5)),
                1.5 * s,
                st,
                egui::StrokeKind::Middle,
            );
            line(&[
                (5.5, 7.0),
                (5.5, 4.5),
                (6.5, 2.5),
                (9.5, 2.5),
                (10.5, 4.5),
                (10.5, 7.0),
            ]);
        }
        Icon::Refresh => {
            let pts: Vec<Pos2> = (0..=20)
                .map(|i| {
                    let a = 0.6 + i as f32 / 20.0 * 4.9;
                    p(8.0 + a.cos() * 5.5, 8.0 + a.sin() * 5.5)
                })
                .collect();
            let end = *pts.last().unwrap_or(&p(8.0, 8.0));
            painter.add(egui::Shape::line(pts, st));
            painter.add(egui::Shape::line(
                vec![
                    end + egui::vec2(-3.0 * s, -s),
                    end,
                    end + egui::vec2(0.5 * s, 3.0 * s),
                ],
                st,
            ));
        }
        Icon::Warning => {
            painter.add(egui::Shape::closed_line(
                vec![p(8.0, 1.5), p(15.0, 14.0), p(1.0, 14.0)],
                st,
            ));
            line(&[(8.0, 6.0), (8.0, 9.5)]);
            painter.circle_filled(p(8.0, 11.8), 0.9 * s, fg);
        }
        Icon::CloudOff => {
            let pts: Vec<Pos2> = (0..=16)
                .map(|i| {
                    let a = std::f32::consts::PI + i as f32 / 16.0 * std::f32::consts::PI;
                    p(8.5 + a.cos() * 4.5, 9.0 + a.sin() * 4.5)
                })
                .collect();
            painter.add(egui::Shape::line(pts, st));
            line(&[
                (4.0, 9.0),
                (2.0, 10.5),
                (3.0, 13.0),
                (13.0, 13.0),
                (14.5, 11.0),
                (13.0, 9.0),
            ]);
            line(&[(2.0, 2.0), (14.0, 14.5)]);
        }
        Icon::Video => {
            painter.rect_stroke(
                Rect::from_min_max(p(1.5, 4.0), p(11.0, 12.0)),
                1.5 * s,
                st,
                egui::StrokeKind::Middle,
            );
            painter.add(egui::Shape::closed_line(
                vec![p(11.0, 7.0), p(14.5, 5.0), p(14.5, 11.0), p(11.0, 9.0)],
                st,
            ));
        }
        Icon::Close => {
            line(&[(3.5, 3.5), (12.5, 12.5)]);
            line(&[(12.5, 3.5), (3.5, 12.5)]);
        }
        Icon::Speaker | Icon::SpeakerMuted => {
            painter.add(egui::Shape::closed_line(
                vec![
                    p(1.5, 6.0),
                    p(4.5, 6.0),
                    p(8.5, 2.5),
                    p(8.5, 13.5),
                    p(4.5, 10.0),
                    p(1.5, 10.0),
                ],
                st,
            ));
            if icon == Icon::Speaker {
                line(&[(10.5, 6.0), (11.5, 8.0), (10.5, 10.0)]);
                line(&[(12.5, 4.0), (14.5, 8.0), (12.5, 12.0)]);
            } else {
                line(&[(10.5, 5.5), (15.0, 10.5)]);
                line(&[(15.0, 5.5), (10.5, 10.5)]);
            }
        }
        Icon::More => {
            for x in [3.5, 8.0, 12.5] {
                painter.circle_filled(p(x, 8.0), 1.3 * s, fg);
            }
        }
        Icon::Bell => {
            // Bell body outline: top loop, curving side, bottom rim, and clapper dot.
            line(&[(7.0, 2.5), (9.0, 2.5)]);
            line(&[(8.0, 2.5), (8.0, 4.0)]);
            painter.add(egui::Shape::line(
                vec![
                    p(4.0, 11.5),
                    p(4.5, 9.5),
                    p(5.5, 7.0),
                    p(6.5, 4.5),
                    p(9.5, 4.5),
                    p(10.5, 7.0),
                    p(11.5, 9.5),
                    p(12.0, 11.5),
                ],
                st,
            ));
            line(&[(3.0, 11.5), (13.0, 11.5)]);
            painter.circle_filled(p(8.0, 13.5), 1.2 * s, fg);
        }
        Icon::Edit => {
            // Diagonal pencil body and tip.
            painter.add(egui::Shape::closed_line(
                vec![
                    p(2.5, 13.5),
                    p(3.5, 10.0),
                    p(10.5, 3.0),
                    p(13.0, 5.5),
                    p(6.0, 12.5),
                ],
                st,
            ));
            line(&[(9.0, 4.5), (11.5, 7.0)]);
        }
        Icon::Trash => {
            line(&[(2.5, 4.5), (13.5, 4.5)]);
            line(&[(6.0, 4.5), (6.5, 2.5), (9.5, 2.5), (10.0, 4.5)]);
            line(&[(4.0, 4.5), (4.5, 13.5), (11.5, 13.5), (12.0, 4.5)]);
            line(&[(6.5, 7.0), (6.5, 11.0)]);
            line(&[(9.5, 7.0), (9.5, 11.0)]);
        }
        Icon::WindowMinimize => {
            line(&[(3.0, 8.5), (13.0, 8.5)]);
        }
        Icon::WindowMaximize => {
            painter.rect_stroke(
                Rect::from_min_max(p(3.0, 3.0), p(13.0, 13.0)),
                0.0,
                st,
                egui::StrokeKind::Middle,
            );
        }
        Icon::WindowRestore => {
            painter.rect_stroke(
                Rect::from_min_max(p(2.5, 5.5), p(10.5, 13.5)),
                0.0,
                st,
                egui::StrokeKind::Middle,
            );
            line(&[
                (5.5, 5.5),
                (5.5, 2.5),
                (13.5, 2.5),
                (13.5, 10.5),
                (10.5, 10.5),
            ]);
        }
        Icon::Mic => {
            // Capsule, the cradle under it, then the stand and its foot.
            painter.rect_stroke(
                Rect::from_min_max(p(6.0, 1.5), p(10.0, 9.5)),
                2.0 * s,
                st,
                egui::StrokeKind::Middle,
            );
            line(&[
                (3.5, 7.5),
                (4.0, 9.5),
                (5.5, 11.0),
                (8.0, 11.8),
                (10.5, 11.0),
                (12.0, 9.5),
                (12.5, 7.5),
            ]);
            line(&[(8.0, 11.8), (8.0, 14.5)]);
            line(&[(5.5, 14.5), (10.5, 14.5)]);
        }
        Icon::EyeOff => {
            // An almond eye, its pupil, and a slash across both.
            line(&[(1.5, 8.0), (4.5, 4.8), (8.0, 3.8), (11.5, 4.8), (14.5, 8.0)]);
            line(&[
                (1.5, 8.0),
                (4.5, 11.2),
                (8.0, 12.2),
                (11.5, 11.2),
                (14.5, 8.0),
            ]);
            painter.circle_stroke(p(8.0, 8.0), 2.0 * s, st);
            line(&[(2.5, 2.5), (13.5, 13.5)]);
        }
        Icon::Tracking => {
            painter.circle_stroke(p(8.0, 8.0), 4.5 * s, st);
            painter.circle_filled(p(8.0, 8.0), 1.5 * s, fg);
            line(&[(8.0, 1.0), (8.0, 4.0)]);
            line(&[(8.0, 12.0), (8.0, 15.0)]);
            line(&[(1.0, 8.0), (4.0, 8.0)]);
            line(&[(12.0, 8.0), (15.0, 8.0)]);
        }
        Icon::Siren => {
            // A dome on a base, with three rays above it.
            line(&[
                (4.5, 12.0),
                (4.5, 9.0),
                (5.5, 7.0),
                (8.0, 6.0),
                (10.5, 7.0),
                (11.5, 9.0),
                (11.5, 12.0),
            ]);
            line(&[(3.0, 13.5), (13.0, 13.5)]);
            line(&[(8.0, 1.5), (8.0, 3.5)]);
            line(&[(3.0, 3.5), (4.3, 4.8)]);
            line(&[(13.0, 3.5), (11.7, 4.8)]);
        }
        Icon::Bulb => {
            painter.circle_stroke(p(8.0, 6.5), 4.5 * s, st);
            line(&[(6.0, 10.5), (6.0, 12.5), (10.0, 12.5), (10.0, 10.5)]);
            line(&[(6.5, 14.5), (9.5, 14.5)]);
        }
        Icon::Flip => {
            line(&[(8.0, 1.5), (8.0, 14.5)]);
            line(&[(6.0, 4.0), (1.5, 12.0), (6.0, 12.0), (6.0, 4.0)]);
            painter.add(egui::Shape::convex_polygon(
                vec![p(10.0, 4.0), p(14.5, 12.0), p(10.0, 12.0)],
                fg,
                Stroke::NONE,
            ));
        }
        Icon::Led => {
            painter.circle_filled(p(8.0, 8.0), 2.5 * s, fg);
            painter.circle_stroke(p(8.0, 8.0), 5.5 * s, st);
        }
    }
}

/// A square, frameless icon button with a tooltip. Disabled buttons show `disabled_tip`.
pub fn button(
    ui: &mut egui::Ui,
    icon: Icon,
    tip: &str,
    enabled: bool,
    selected: bool,
) -> egui::Response {
    button_sized(ui, icon, tip, enabled, selected, size::ICON_BUTTON)
}

pub fn button_sized(
    ui: &mut egui::Ui,
    icon: Icon,
    tip: &str,
    enabled: bool,
    selected: bool,
    side: f32,
) -> egui::Response {
    button_with_palette(ui, theme::palette(), icon, tip, enabled, selected, side)
}

/// Icon button drawn over dark video tiles (always uses the dark palette).
pub fn button_on_dark(
    ui: &mut egui::Ui,
    icon: Icon,
    tip: &str,
    enabled: bool,
    selected: bool,
    side: f32,
) -> egui::Response {
    button_with_palette(ui, &theme::DARK, icon, tip, enabled, selected, side)
}

fn button_with_palette(
    ui: &mut egui::Ui,
    p: &Palette,
    icon: Icon,
    tip: &str,
    enabled: bool,
    selected: bool,
    side: f32,
) -> egui::Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(side, side), sense);
    let resp = resp.on_hover_text(tip);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, tip));
    if ui.is_rect_visible(rect) {
        let bg = if !enabled {
            p.transparent
        } else if resp.is_pointer_button_down_on() {
            p.border_strong
        } else if selected {
            p.bg_active
        } else if resp.hovered() {
            p.bg_hover
        } else {
            p.transparent
        };
        let r = egui::CornerRadius::same(radius::MD);
        ui.painter().rect_filled(rect, r, bg);
        if resp.has_focus() {
            ui.painter().rect_stroke(
                rect,
                r,
                Stroke::new(2.0, p.accent),
                egui::StrokeKind::Inside,
            );
        }
        let fg = if !enabled {
            p.offline
        } else if selected || resp.hovered() {
            p.text
        } else {
            p.text_muted
        };
        paint(ui.painter(), rect.shrink(side * 0.24), icon, fg);
    }
    resp
}
