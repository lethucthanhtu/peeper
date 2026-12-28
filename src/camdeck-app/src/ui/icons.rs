//! Vector icons painted with the egui painter.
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
    /// Calendar page: jump to today.
    Calendar,
    /// Speed lines: motion detected.
    Motion,
    /// Head and shoulders: a person.
    Person,
    /// Car side view: a vehicle.
    Car,
    /// Paw print: a pet.
    Paw,
    /// Face frame with eyes: face detection.
    Face,
    /// Face with an open mouth: a baby crying.
    Baby,
    /// Doorbell plate with a button.
    Doorbell,
    /// A line with an arrow crossing it.
    LineCross,
    /// A dashed area with a dot inside: region intrusion.
    Region,
    /// Grouped camera areas / floor-plan layout (Settings > Areas).
    Areas,
    /// Arcs from a sensor: PIR.
    Pir,
    /// Hatched lens: tampering or a covered lens.
    Tamper,
    /// Battery outline with a low level.
    Battery,
    /// Memory card with a notched corner.
    SdCard,
    /// Shield: defence (arming) mode.
    Shield,
    /// Flame: smoke or gas.
    Flame,
    /// Water drop: leak.
    Drop,
    /// Open door: a door or window contact.
    Door,
    /// Circle with an "i": the About button.
    Info,
    /// Magnifier: the camera list search field.
    Search,
    /// Crescent moon: a battery camera that sleeps and is waking.
    Moon,
    /// A leaf: Eco mode, drawn as an outline when off.
    Leaf,
    /// The same leaf filled: Eco mode is on. The shape, not only the colour, tells the state.
    LeafFilled,
    /// A push pin: a More-menu action that is not on the hover bar.
    Pin,
    /// The same pin filled: the action is pinned to the hover bar.
    PinFilled,
    /// Filled triangle: resume playback.
    Play,
    /// Two bars: pause playback.
    Pause,
    /// Sun: Appearance section and Light theme.
    Sun,
    /// Open eye: View picture / reveal password.
    Eye,
    /// Outlined right-pointing triangle: Play back.
    PlayOutline,
    /// Checkmark: selected / done / up to date.
    Check,
    /// Game controller: Gamepad settings section.
    Gamepad,
    /// Power symbol: Start-up and updates section.
    Power,
    /// Horizontal sliders: Settings header and Advanced section.
    Sliders,
    /// Microchip: Local detection section.
    Cpu,
    /// Keyboard: manual camera entry card.
    Keyboard,
    /// Right arrow: time range separator.
    ArrowRight,
    /// Drive / storage icon: Storage settings section.
    Disk,
    /// Plug: the MCP (AI agent connection) settings section.
    Plug,
    /// Two overlapping sheets: the Copy button.
    Copy,
    /// Three rows, each a dot and a line: the camera list's list view.
    ListRows,
    /// Two stacked cards with a picture band: the camera list's card view.
    Cards,
    /// Structured header and rows: the PTZ preset picker's table view.
    Table,
    /// Three stacked layers: every provider at once (the rail's "All cameras").
    Stack,
}

/// The icon for an event kind, shared by toasts, the notification centre and settings.
pub fn event_kind_icon(kind: &camdeck_core::caps::EventKind) -> Icon {
    use camdeck_core::caps::EventKind as K;
    match kind {
        K::Motion => Icon::Motion,
        K::Person => Icon::Person,
        K::Vehicle => Icon::Car,
        K::Pet => Icon::Paw,
        K::Face => Icon::Face,
        K::LineCrossing => Icon::LineCross,
        K::Intrusion => Icon::Region,
        K::Pir => Icon::Pir,
        K::Sound => Icon::Speaker,
        K::Speech => Icon::Mic,
        K::BabyCry => Icon::Baby,
        K::Doorbell => Icon::Doorbell,
        K::Tamper => Icon::Tamper,
        K::SceneChange => Icon::Camera,
        K::VideoLoss => Icon::Video,
        K::DoorContact => Icon::Door,
        K::Emergency => Icon::Siren,
        K::Smoke | K::Gas => Icon::Flame,
        K::WaterLeak => Icon::Drop,
        K::LowBattery => Icon::Battery,
        K::Storage => Icon::SdCard,
        K::Offline => Icon::CloudOff,
        K::Online => Icon::Link,
        K::Privacy => Icon::EyeOff,
        K::Defence => Icon::Shield,
        K::Other(_) => Icon::Warning,
    }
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
            // Laid out in device pixels so every square has the same whole-pixel size and
            // sharp edges, even 16 small ones at 125 % or 150 % scaling.
            let ppp = painter.pixels_per_point();
            let gap_pt = if cells == 4 { 1.0 } else { 1.5 };
            let gap = (gap_pt * s * ppp).round().max(1.0);
            let span = (13.0 * s * ppp).round();
            let cell = ((span - gap * (cells as f32 - 1.0)) / cells as f32)
                .floor()
                .max(1.0);
            let used = cell * cells as f32 + gap * (cells as f32 - 1.0);
            let left = (rect.center().x * ppp - used / 2.0).round();
            let top = (rect.center().y * ppp - used / 2.0).round();
            for r in 0..cells {
                for c in 0..cells {
                    let x = left + c as f32 * (cell + gap);
                    let y = top + r as f32 * (cell + gap);
                    let px = Rect::from_min_size(Pos2::new(x, y), egui::vec2(cell, cell));
                    painter.rect_filled(px / ppp, s, fg);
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
        Icon::Calendar => {
            painter.rect_stroke(
                Rect::from_min_max(p(2.5, 3.5), p(13.5, 13.5)),
                s,
                st,
                egui::StrokeKind::Middle,
            );
            line(&[(2.5, 6.5), (13.5, 6.5)]);
            line(&[(5.5, 2.0), (5.5, 4.5)]);
            line(&[(10.5, 2.0), (10.5, 4.5)]);
            painter.rect_filled(Rect::from_min_max(p(5.0, 8.5), p(8.0, 11.5)), 0.5 * s, fg);
        }
        Icon::Motion => {
            line(&[(1.5, 5.0), (6.0, 5.0)]);
            line(&[(3.0, 8.0), (8.0, 8.0)]);
            line(&[(1.5, 11.0), (6.0, 11.0)]);
            line(&[(9.5, 3.5), (14.0, 8.0), (9.5, 12.5)]);
        }
        Icon::Person => {
            painter.circle_stroke(p(8.0, 5.0), 2.75 * s, st);
            line(&[
                (2.5, 14.5),
                (3.5, 11.0),
                (6.0, 9.5),
                (10.0, 9.5),
                (12.5, 11.0),
                (13.5, 14.5),
            ]);
        }
        Icon::Car => {
            line(&[
                (1.5, 11.5),
                (1.5, 8.5),
                (4.0, 8.0),
                (5.5, 5.0),
                (10.5, 5.0),
                (12.5, 8.0),
                (14.5, 8.5),
                (14.5, 11.5),
                (1.5, 11.5),
            ]);
            painter.circle_filled(p(4.5, 11.8), 1.6 * s, fg);
            painter.circle_filled(p(11.5, 11.8), 1.6 * s, fg);
        }
        Icon::Paw => {
            painter.circle_filled(p(8.0, 10.5), 3.0 * s, fg);
            for (x, y) in [(3.5, 6.5), (6.3, 4.0), (9.7, 4.0), (12.5, 6.5)] {
                painter.circle_filled(p(x, y), 1.4 * s, fg);
            }
        }
        Icon::Face => {
            corners(&line);
            painter.circle_filled(p(6.0, 7.0), 1.0 * s, fg);
            painter.circle_filled(p(10.0, 7.0), 1.0 * s, fg);
            line(&[(6.0, 10.5), (8.0, 11.5), (10.0, 10.5)]);
        }
        Icon::Baby => {
            painter.circle_stroke(p(8.0, 8.5), 6.0 * s, st);
            line(&[(5.0, 7.0), (7.0, 7.5)]);
            line(&[(11.0, 7.0), (9.0, 7.5)]);
            painter.circle_stroke(p(8.0, 11.0), 1.4 * s, st);
            line(&[(7.0, 2.5), (8.0, 1.5), (9.0, 2.5)]);
        }
        Icon::Doorbell => {
            painter.rect_stroke(
                Rect::from_min_max(p(4.0, 1.5), p(12.0, 14.5)),
                2.0 * s,
                st,
                egui::StrokeKind::Middle,
            );
            painter.circle_stroke(p(8.0, 10.0), 2.0 * s, st);
            line(&[(6.5, 4.5), (9.5, 4.5)]);
        }
        Icon::LineCross => {
            line(&[(8.0, 1.5), (8.0, 14.5)]);
            line(&[(2.0, 8.0), (13.5, 8.0)]);
            line(&[(10.5, 5.0), (13.5, 8.0), (10.5, 11.0)]);
        }
        Icon::Region => {
            corners(&line);
            line(&[(7.0, 2.0), (9.0, 2.0)]);
            line(&[(7.0, 14.0), (9.0, 14.0)]);
            line(&[(2.0, 7.0), (2.0, 9.0)]);
            line(&[(14.0, 7.0), (14.0, 9.0)]);
            painter.circle_filled(p(8.0, 8.0), 2.0 * s, fg);
        }
        Icon::Areas => {
            painter.rect_stroke(
                Rect::from_min_max(p(2.0, 2.0), p(14.0, 14.0)),
                1.5 * s,
                st,
                egui::StrokeKind::Middle,
            );
            line(&[(8.5, 2.0), (8.5, 14.0)]);
            line(&[(2.0, 8.5), (8.5, 8.5)]);
        }
        Icon::Pir => {
            painter.circle_filled(p(3.0, 8.0), 1.5 * s, fg);
            line(&[(6.0, 5.0), (7.0, 8.0), (6.0, 11.0)]);
            line(&[(9.0, 3.0), (10.5, 8.0), (9.0, 13.0)]);
            line(&[(12.0, 1.5), (14.0, 8.0), (12.0, 14.5)]);
        }
        Icon::Tamper => {
            painter.circle_stroke(p(8.0, 8.0), 6.0 * s, st);
            line(&[(4.0, 9.5), (9.5, 4.0)]);
            line(&[(5.5, 12.0), (12.0, 5.5)]);
        }
        Icon::Battery => {
            painter.rect_stroke(
                Rect::from_min_max(p(1.5, 4.5), p(13.0, 11.5)),
                s,
                st,
                egui::StrokeKind::Middle,
            );
            line(&[(14.5, 6.5), (14.5, 9.5)]);
            painter.rect_filled(Rect::from_min_max(p(3.0, 6.0), p(5.5, 10.0)), 0.0, fg);
        }
        Icon::SdCard => {
            line(&[
                (6.0, 1.5),
                (13.0, 1.5),
                (13.0, 14.5),
                (3.0, 14.5),
                (3.0, 4.5),
                (6.0, 1.5),
            ]);
            line(&[(7.0, 4.0), (7.0, 6.5)]);
            line(&[(9.5, 4.0), (9.5, 6.5)]);
        }
        Icon::Shield => {
            line(&[
                (8.0, 1.5),
                (13.5, 3.5),
                (13.0, 9.0),
                (8.0, 14.5),
                (3.0, 9.0),
                (2.5, 3.5),
                (8.0, 1.5),
            ]);
            line(&[(5.5, 8.0), (7.5, 10.0), (11.0, 6.0)]);
        }
        Icon::Flame => {
            line(&[
                (8.0, 1.5),
                (12.0, 6.5),
                (12.5, 10.5),
                (10.5, 13.8),
                (8.0, 14.5),
                (5.5, 13.8),
                (3.5, 10.5),
                (4.0, 7.5),
                (6.0, 9.0),
                (8.0, 1.5),
            ]);
        }
        Icon::Drop => {
            line(&[
                (8.0, 1.5),
                (12.0, 8.0),
                (12.0, 10.5),
                (10.5, 13.5),
                (8.0, 14.5),
                (5.5, 13.5),
                (4.0, 10.5),
                (4.0, 8.0),
                (8.0, 1.5),
            ]);
        }
        Icon::Door => {
            line(&[(2.5, 14.5), (13.5, 14.5)]);
            line(&[(4.0, 14.5), (4.0, 1.5), (12.0, 1.5), (12.0, 14.5)]);
            line(&[(4.0, 1.5), (9.0, 3.0), (9.0, 14.5)]);
            painter.circle_filled(p(7.5, 8.5), 0.9 * s, fg);
        }
        Icon::Info => {
            painter.circle_stroke(p(8.0, 8.0), 6.0 * s, st);
            line(&[(8.0, 7.2), (8.0, 11.2)]);
            painter.circle_filled(p(8.0, 4.9), 0.9 * s, fg);
        }
        Icon::Search => {
            painter.circle_stroke(p(7.0, 7.0), 4.5 * s, st);
            line(&[(10.4, 10.4), (14.0, 14.0)]);
        }
        Icon::Play => {
            painter.add(egui::Shape::convex_polygon(
                vec![p(4.5, 2.5), p(13.0, 8.0), p(4.5, 13.5)],
                fg,
                Stroke::NONE,
            ));
        }
        Icon::Pause => {
            painter.rect_filled(Rect::from_min_max(p(3.5, 2.5), p(6.5, 13.5)), s, fg);
            painter.rect_filled(Rect::from_min_max(p(9.5, 2.5), p(12.5, 13.5)), s, fg);
        }
        Icon::Moon => {
            // A crescent: the long arc of a circle (centre 8,8, r 6) closed by the arc of a
            // second circle (centre 11,5, r 5); both circles meet at (13.9,9.1) and (6.9,2.1).
            let outer = (0..=18).map(|i| {
                let a = 0.18 + i as f32 / 18.0 * 4.35;
                p(8.0 + a.cos() * 6.0, 8.0 + a.sin() * 6.0)
            });
            let inner = (0..=12).map(|i| {
                let a = 3.76 - i as f32 / 12.0 * 2.81;
                p(11.0 + a.cos() * 5.0, 5.0 + a.sin() * 5.0)
            });
            painter.add(egui::Shape::line(outer.chain(inner).collect(), st));
        }
        Icon::Leaf | Icon::LeafFilled => {
            // A leaf from the bottom left to the top right with a stem; the outline leaf also
            // has a midrib, the filled one is solid.
            let outline: Vec<Pos2> = leaf_outline().iter().map(|&(x, y)| p(x, y)).collect();
            if icon == Icon::LeafFilled {
                painter.add(egui::Shape::convex_polygon(
                    outline.clone(),
                    fg,
                    Stroke::NONE,
                ));
            }
            painter.add(egui::Shape::closed_line(outline, st));
            line(&[(2.0, 14.0), (4.5, 11.5)]);
            if icon == Icon::Leaf {
                line(&[(4.5, 11.5), (11.0, 5.0)]);
            }
        }
        Icon::Pin | Icon::PinFilled => {
            // A push pin: a cap, a body that widens to its collar, and the needle below.
            let body: Vec<Pos2> = [
                (6.0, 2.5),
                (10.0, 2.5),
                (10.0, 6.5),
                (12.0, 9.5),
                (4.0, 9.5),
                (6.0, 6.5),
            ]
            .iter()
            .map(|&(x, y)| p(x, y))
            .collect();
            if icon == Icon::PinFilled {
                painter.add(egui::Shape::convex_polygon(body.clone(), fg, Stroke::NONE));
            }
            painter.add(egui::Shape::closed_line(body, st));
            line(&[(5.0, 2.5), (11.0, 2.5)]);
            line(&[(8.0, 9.5), (8.0, 14.5)]);
        }
        Icon::Sun => {
            painter.circle_stroke(p(8.0, 8.0), 3.0 * s, st);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::FRAC_PI_4;
                let (sin, cos) = a.sin_cos();
                line(&[
                    (8.0 + cos * 4.8, 8.0 + sin * 4.8),
                    (8.0 + cos * 6.8, 8.0 + sin * 6.8),
                ]);
            }
        }
        Icon::Eye => {
            line(&[(1.5, 8.0), (4.5, 4.5), (8.0, 3.8), (11.5, 4.5), (14.5, 8.0)]);
            line(&[
                (1.5, 8.0),
                (4.5, 11.5),
                (8.0, 12.2),
                (11.5, 11.5),
                (14.5, 8.0),
            ]);
            painter.circle_stroke(p(8.0, 8.0), 2.1 * s, st);
        }
        Icon::PlayOutline => {
            painter.add(egui::Shape::closed_line(
                vec![p(4.5, 2.8), p(13.2, 8.0), p(4.5, 13.2)],
                st,
            ));
        }
        Icon::Check => {
            line(&[(3.0, 8.5), (6.5, 12.0), (13.0, 4.5)]);
        }
        Icon::Gamepad => {
            painter.rect_stroke(
                Rect::from_min_max(p(1.5, 4.5), p(14.5, 12.5)),
                3.0 * s,
                st,
                egui::StrokeKind::Middle,
            );
            line(&[(4.5, 8.5), (7.5, 8.5)]);
            line(&[(6.0, 7.0), (6.0, 10.0)]);
            painter.circle_filled(p(10.5, 7.6), 0.9 * s, fg);
            painter.circle_filled(p(12.2, 9.4), 0.9 * s, fg);
        }
        Icon::Power => {
            line(&[(8.0, 2.0), (8.0, 7.5)]);
            let pts: Vec<Pos2> = (0..=18)
                .map(|i| {
                    let a = -std::f32::consts::FRAC_PI_2 + 0.55 + i as f32 / 18.0 * 5.18;
                    p(8.0 + a.cos() * 5.2, 8.5 + a.sin() * 5.2)
                })
                .collect();
            painter.add(egui::Shape::line(pts, st));
        }
        Icon::Sliders => {
            line(&[(2.0, 4.0), (14.0, 4.0)]);
            line(&[(2.0, 8.0), (14.0, 8.0)]);
            line(&[(2.0, 12.0), (14.0, 12.0)]);
            painter.circle_filled(p(5.5, 4.0), 1.6 * s, fg);
            painter.circle_filled(p(10.5, 8.0), 1.6 * s, fg);
            painter.circle_filled(p(6.5, 12.0), 1.6 * s, fg);
        }
        Icon::Cpu => {
            painter.rect_stroke(
                Rect::from_min_max(p(4.0, 4.0), p(12.0, 12.0)),
                1.5 * s,
                st,
                egui::StrokeKind::Middle,
            );
            for offset in [6.0, 10.0] {
                line(&[(offset, 1.5), (offset, 4.0)]);
                line(&[(offset, 12.0), (offset, 14.5)]);
                line(&[(1.5, offset), (4.0, offset)]);
                line(&[(12.0, offset), (14.5, offset)]);
            }
        }
        Icon::Keyboard => {
            painter.rect_stroke(
                Rect::from_min_max(p(1.5, 3.5), p(14.5, 12.5)),
                2.0 * s,
                st,
                egui::StrokeKind::Middle,
            );
            for x in [4.0, 7.0, 10.0, 12.0] {
                painter.circle_filled(p(x, 6.5), 0.7 * s, fg);
            }
            line(&[(4.5, 9.8), (11.5, 9.8)]);
        }
        Icon::ArrowRight => {
            line(&[(2.5, 8.0), (13.0, 8.0)]);
            line(&[(9.5, 4.5), (13.0, 8.0), (9.5, 11.5)]);
        }
        Icon::Disk => {
            painter.rect_stroke(
                Rect::from_min_max(p(2.0, 3.0), p(14.0, 13.0)),
                2.0 * s,
                st,
                egui::StrokeKind::Middle,
            );
            line(&[(2.0, 9.0), (14.0, 9.0)]);
            painter.circle_filled(p(11.0, 11.0), 0.9 * s, fg);
        }
        Icon::Plug => {
            // Two prongs, the plug body and the cord.
            line(&[(6.0, 1.5), (6.0, 5.0)]);
            line(&[(10.0, 1.5), (10.0, 5.0)]);
            line(&[(3.5, 5.0), (12.5, 5.0)]);
            line(&[
                (4.5, 5.0),
                (4.5, 8.0),
                (8.0, 11.0),
                (11.5, 8.0),
                (11.5, 5.0),
            ]);
            line(&[(8.0, 11.0), (8.0, 14.5)]);
        }
        Icon::Copy => {
            // The sheet behind (an L along its top and left), then the sheet in front.
            line(&[
                (10.5, 4.0),
                (10.5, 2.5),
                (2.5, 2.5),
                (2.5, 10.5),
                (4.0, 10.5),
            ]);
            painter.rect_stroke(
                Rect::from_min_max(p(5.5, 5.5), p(13.5, 13.5)),
                1.5 * s,
                st,
                egui::StrokeKind::Middle,
            );
        }
        Icon::ListRows => {
            for y in [3.5, 8.0, 12.5] {
                painter.circle_filled(p(2.75, y), 1.1 * s, fg);
                line(&[(5.5, y), (14.0, y)]);
            }
        }
        Icon::Cards => {
            for (top, bottom) in [(1.5, 7.0), (9.0, 14.5)] {
                painter.rect_stroke(
                    Rect::from_min_max(p(1.5, top), p(14.5, bottom)),
                    1.5 * s,
                    st,
                    egui::StrokeKind::Middle,
                );
                // The picture band on the card's left.
                painter.rect_filled(Rect::from_min_max(p(1.5, top), p(6.5, bottom)), 1.5 * s, fg);
            }
        }
        Icon::Table => {
            painter.rect_stroke(
                Rect::from_min_max(p(1.5, 2.0), p(14.5, 14.0)),
                1.5 * s,
                st,
                egui::StrokeKind::Middle,
            );
            line(&[(1.5, 5.75), (14.5, 5.75)]);
            line(&[(1.5, 9.75), (14.5, 9.75)]);
            line(&[(6.0, 5.75), (6.0, 14.0)]);
        }
        Icon::Stack => {
            line(&[(8.0, 1.5), (14.5, 5.0), (8.0, 8.5), (1.5, 5.0), (8.0, 1.5)]);
            line(&[(1.5, 8.0), (8.0, 11.5), (14.5, 8.0)]);
            line(&[(1.5, 11.0), (8.0, 14.5), (14.5, 11.0)]);
        }
    }
}

/// The leaf outline on the 16-unit grid: a lens from the stem (4.5,11.5) to the tip
/// (14,2), bulging to the upper left and lower right. Convex, so it can be filled. Worked out
/// once and kept, since the Eco button draws it every frame.
fn leaf_outline() -> &'static [(f32, f32)] {
    static LEAF: std::sync::OnceLock<Vec<(f32, f32)>> = std::sync::OnceLock::new();
    LEAF.get_or_init(leaf_outline_points)
}

fn leaf_outline_points() -> Vec<(f32, f32)> {
    let (a, b) = ((4.5_f32, 11.5_f32), (14.0_f32, 2.0_f32));
    let mid = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
    // The unit normal of the stem-to-tip axis and how far the sides bulge out.
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = (dx * dx + dy * dy).sqrt();
    let n = (-dy / len, dx / len);
    let bulge = 3.6;
    let mut pts = Vec::with_capacity(24);
    for side in [1.0_f32, -1.0] {
        for i in 0..=11 {
            let t = if side > 0.0 {
                i as f32 / 11.0
            } else {
                1.0 - i as f32 / 11.0
            };
            // A quadratic curve through the midpoint pushed out by `bulge`.
            let ctrl = (
                mid.0 + n.0 * bulge * 2.0 * side,
                mid.1 + n.1 * bulge * 2.0 * side,
            );
            let u = 1.0 - t;
            let x = u * u * a.0 + 2.0 * u * t * ctrl.0 + t * t * b.0;
            let y = u * u * a.1 + 2.0 * u * t * ctrl.1 + t * t * b.1;
            if side < 0.0 && (i == 0 || i == 11) {
                continue;
            }
            pts.push((x, y));
        }
    }
    pts
}

/// A point on the 16-unit icon grid.
type Pt = (f32, f32);

/// Four corner brackets framing the 16-unit grid (face and region icons).
fn corners(line: &dyn Fn(&[Pt])) {
    line(&[(2.0, 5.0), (2.0, 2.0), (5.0, 2.0)]);
    line(&[(11.0, 2.0), (14.0, 2.0), (14.0, 5.0)]);
    line(&[(2.0, 11.0), (2.0, 14.0), (5.0, 14.0)]);
    line(&[(11.0, 14.0), (14.0, 14.0), (14.0, 11.0)]);
}

/// A non-interactive icon of `side` points, laid out like a small label.
pub fn glyph(ui: &mut egui::Ui, icon: Icon, side: f32, fg: Color32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(side, side), Sense::hover());
    paint(ui.painter(), rect, icon, fg);
    resp
}

/// An alarm kind as icon + short title. Unknown vendor codes show the raw
/// code on hover, so nothing the camera sends is hidden.
pub fn event_kind_chip(
    ui: &mut egui::Ui,
    kind: &camdeck_core::caps::EventKind,
    font: egui::FontId,
    fg: Color32,
) -> egui::Response {
    let side = font.size;
    let resp = ui
        .horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            glyph(ui, event_kind_icon(kind), side, fg);
            ui.label(
                egui::RichText::new(crate::i18n::event_kind_label(kind))
                    .font(font)
                    .color(fg),
            );
        })
        .response;
    match kind.raw() {
        Some(code)
            if code != crate::preset_schedule::EVENT_KIND
                && code != crate::area_sync::EVENT_KIND =>
        {
            resp.on_hover_text(crate::i18n::event_kind_raw_code(code))
        }
        _ => resp,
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
    button_with_palette(ui, theme::dark(), icon, tip, enabled, selected, side)
}

/// Round icon button over dark video, for the fullscreen tool pill. `on_fill` fills it while
/// `selected` (red for REC); the icon then turns white.
pub fn round_on_dark(
    ui: &mut egui::Ui,
    icon: Icon,
    tip: &str,
    enabled: bool,
    selected: bool,
    on_fill: Color32,
    side: f32,
) -> egui::Response {
    let corner = egui::CornerRadius::same((side / 2.0).round().min(255.0) as u8);
    let look = Look {
        corner,
        on_fill: Some(on_fill),
    };
    icon_button(ui, theme::dark(), icon, tip, enabled, selected, side, look)
}

/// The shape of an icon button and the fill it takes while selected.
struct Look {
    corner: egui::CornerRadius,
    /// `None`: the palette's `bg_active`.
    on_fill: Option<Color32>,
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
    let look = Look {
        corner: egui::CornerRadius::same(radius::MD),
        on_fill: None,
    };
    icon_button(ui, p, icon, tip, enabled, selected, side, look)
}

#[allow(clippy::too_many_arguments)]
fn icon_button(
    ui: &mut egui::Ui,
    p: &Palette,
    icon: Icon,
    tip: &str,
    enabled: bool,
    selected: bool,
    side: f32,
    look: Look,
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
            look.on_fill.unwrap_or(p.bg_active)
        } else if resp.hovered() {
            p.bg_hover
        } else {
            p.transparent
        };
        let r = look.corner;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_leaf_outline_is_worked_out_once_and_reused() {
        let first = leaf_outline();
        assert_eq!(first.len(), 22);
        assert!(std::ptr::eq(first, leaf_outline()));
    }
}
