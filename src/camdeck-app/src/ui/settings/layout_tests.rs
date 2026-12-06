//! Layout tests for the Settings sections: at the narrowest supported width, in both languages and
//! both themes, no text may be clipped, spill out of its card or overlap a sibling.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use camdeck_config::paths::DataDir;
use camdeck_core::secret::{InMemorySecretStore, SecretStore};
use eframe::egui::{self, Rect};

use super::*;
use crate::i18n::Lang;
use crate::ui::detect_overlay::Status;
use crate::ui::shortcut_settings::ShortcutPanel;
use crate::ui::theme::ThemeMode;

/// The narrowest Settings dialog: `min_size(540.0, 400.0)` in `ui::dialog`.
const MIN_W: f32 = 540.0;
/// The default Settings dialog: `default_size(720.0, 540.0)` in `ui::dialog`.
const DEFAULT_W: f32 = 720.0;
/// Tall enough that the scroll area never clips vertically: only the width is under test.
const TALL: f32 = 3200.0;
/// The inner margin of a settings card, see [`theme::settings_group`].
const CARD_MARGIN: f32 = 14.0;
/// Rounding slack for text measured in float pixels.
const EPS: f32 = 0.5;

struct Run {
    s: String,
    rect: Rect,
    clip: Rect,
}

#[derive(Default)]
struct Frame {
    texts: Vec<Run>,
    cards: Vec<Rect>,
    /// Small filled shapes: toggles, switches, radio and slider parts.
    controls: Vec<Rect>,
}

fn collect(shape: &egui::Shape, clip: Rect, out: &mut Frame, card: egui::Color32) {
    match shape {
        egui::Shape::Text(t) => out.texts.push(Run {
            s: t.galley.text().to_owned(),
            rect: t.galley.rect.translate(t.pos.to_vec2()),
            clip,
        }),
        egui::Shape::Rect(r) => {
            if r.fill == card && r.rect.width() > 150.0 {
                out.cards.push(r.rect);
            } else if r.rect.width() <= 60.0 && r.rect.height() <= 40.0 && r.fill.a() > 0 {
                out.controls.push(r.rect);
            }
        }
        egui::Shape::Vec(v) => v.iter().for_each(|s| collect(s, clip, out, card)),
        _ => {}
    }
}

struct Setup {
    state: AppState,
    status: Status,
    backend: Option<crate::detect::backend::Backend>,
    _home: tempfile::TempDir,
}

fn setup(status: Status) -> Setup {
    use camdeck_config::model::{Config, Layout};
    let home = tempfile::tempdir().expect("tempdir");
    let data_dir = DataDir::resolve(Some(home.path().join("data").into()), home.path());
    let mut state = AppState::new(&data_dir, &Config::default(), Layout::default());
    state.settings.detection.enabled = true;
    Setup {
        state,
        status,
        backend: Some(crate::detect::backend::Backend::Cpu),
        _home: home,
    }
}

/// Renders the Settings body (rail and pane) at `width` and returns what it painted.
fn render(s: &Setup, section: SettingsSection, width: f32, lang: Lang, mode: ThemeMode) -> Frame {
    render_with(s, section, width, lang, mode, ShortcutPanel::default())
}

/// [`render`] with the Shortcuts page already in a given state (capturing, reserved, conflict).
fn render_with(
    s: &Setup,
    section: SettingsSection,
    width: f32,
    lang: Lang,
    mode: ThemeMode,
    shortcuts: ShortcutPanel,
) -> Frame {
    crate::i18n::set_lang(lang);
    let tokio = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    let home = tempfile::tempdir().expect("tempdir");
    let data_dir = DataDir::resolve(Some(home.path().join("data").into()), home.path());
    let store: Arc<dyn SecretStore> = Arc::new(InMemorySecretStore::new());
    let states: crate::ui::bridges::StateLookup = Arc::new(|_| None);
    let login_steps = Arc::new(Mutex::new(HashMap::new()));
    let bridges_root = home.path().join("bridges");
    let dialogs = DialogContext {
        data_dir: &data_dir,
        store: &store,
        discovery: None,
        runtime_handle: tokio.handle(),
        bridges_root: &bridges_root,
        bridge_states: &states,
        login_steps: &login_steps,
    };
    let ctx = egui::Context::default();
    theme::install(&ctx);
    theme::set_mode(mode);
    ctx.set_theme(match mode {
        ThemeMode::Dark => egui::Theme::Dark,
        ThemeMode::Light => egui::Theme::Light,
    });
    let mut mem = SettingsState {
        section,
        detect_status: s.status,
        detect_backend: s.backend,
        // Short folders: a text field scrolls a long path by design, so it is not a defect.
        input: r"E:\Snaps".to_owned(),
        loaded: true,
        shortcuts,
        record: RecordDirField {
            input: r"E:\Rec".to_owned(),
            loaded: true,
            ..RecordDirField::default()
        },
        ..SettingsState::default()
    };
    let card = theme::palette().bg_card;
    let mut frame = Frame::default();
    // About six frames let the layout settle (see the vault pattern note).
    for _ in 0..6 {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(width, TALL),
            )),
            ..egui::RawInput::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            let _ = show_body(ui, &s.state, &dialogs, &mut mem);
        });
        out.textures_delta.clear();
        frame = Frame::default();
        for c in &out.shapes {
            collect(&c.shape, c.clip_rect, &mut frame, card);
        }
    }
    frame
}

/// Every layout defect of one render, as human-readable lines.
fn defects(f: &Frame, width: f32) -> Vec<String> {
    let mut bad = Vec::new();
    let nav_w = size::SETTINGS_NAV_W.min((width * 0.34).max(132.0));
    // The rail frame has a 10 px inner margin.
    let nav_right = nav_w - 10.0;
    for t in &f.texts {
        if t.rect.left() < t.clip.left() - EPS || t.rect.right() > t.clip.right() + EPS {
            bad.push(format!(
                "{:?} is clipped: {:?} outside {:?}",
                t.s, t.rect, t.clip
            ));
        }
        if t.rect.right() > width + EPS {
            bad.push(format!(
                "{:?} leaves the dialog ({} > {width})",
                t.s,
                t.rect.right()
            ));
        }
        let in_rail = t.rect.left() < nav_w;
        if in_rail && t.rect.right() > nav_right + EPS {
            bad.push(format!(
                "rail label {:?} overflows its pill ({} > {nav_right})",
                t.s,
                t.rect.right()
            ));
        }
        for card in &f.cards {
            let inside = card.x_range().contains(t.rect.left())
                && card.y_range().contains(t.rect.center().y);
            if inside && t.rect.right() > card.right() - CARD_MARGIN + EPS {
                bad.push(format!(
                    "{:?} spills out of its card ({} > {})",
                    t.s,
                    t.rect.right(),
                    card.right() - CARD_MARGIN
                ));
            }
        }
    }
    for c in &f.controls {
        for card in &f.cards {
            if card.y_range().contains(c.center().y)
                && card.x_range().contains(c.left())
                && c.right() > card.right() - CARD_MARGIN + EPS
            {
                bad.push(format!("a control {c:?} spills out of its card {card:?}"));
            }
        }
    }
    for (i, a) in f.texts.iter().enumerate() {
        for b in &f.texts[i + 1..] {
            let i = a.rect.intersect(b.rect);
            if i.is_positive() && i.width() * i.height() > 1.0 {
                bad.push(format!("{:?} overlaps {:?} ({:?})", a.s, b.s, i));
            }
        }
    }
    for c in &f.controls {
        for t in &f.texts {
            let i = c.intersect(t.rect);
            let own = c.contains_rect(t.rect) || t.rect.contains_rect(*c);
            if !own && i.is_positive() && i.width() * i.height() > 1.0 {
                bad.push(format!("control {c:?} covers {:?} ({:?})", t.s, t.rect));
            }
        }
    }
    bad
}

fn check(section: SettingsSection, status: Status) {
    let _restore = RestoreLang;
    let s = setup(status);
    let mut all = Vec::new();
    for lang in [Lang::Vi, Lang::En] {
        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            for width in [MIN_W, DEFAULT_W] {
                let f = render(&s, section, width, lang, mode);
                assert!(!f.texts.is_empty(), "nothing painted");
                for d in defects(&f, width) {
                    all.push(format!("[{lang:?} {mode:?} {width}] {d}"));
                }
            }
        }
    }
    assert!(all.is_empty(), "{} defects:\n{}", all.len(), all.join("\n"));
}

/// Restores the default test language even when an assertion panics.
struct RestoreLang;

impl Drop for RestoreLang {
    fn drop(&mut self) {
        crate::i18n::set_lang(Lang::Vi);
        theme::set_mode(ThemeMode::Dark);
    }
}

#[test]
fn the_startup_section_fits_the_narrowest_dialog() {
    check(SettingsSection::Startup, Status::Off);
}

#[test]
fn the_detection_section_fits_the_narrowest_dialog() {
    check(SettingsSection::Detection, Status::Running);
}

#[test]
fn the_detection_section_fits_with_the_longest_status() {
    check(SettingsSection::Detection, Status::NoCameraAdded);
    check(SettingsSection::Detection, Status::NoFrames);
    check(SettingsSection::Detection, Status::ModelFailed);
}

#[test]
fn the_other_sections_fit_the_narrowest_dialog() {
    for sec in [
        SettingsSection::Appearance,
        SettingsSection::Storage,
        SettingsSection::Notifications,
        SettingsSection::Gamepad,
        SettingsSection::Shortcuts,
        SettingsSection::Advanced,
    ] {
        check(sec, Status::Off);
    }
}

/// The pending states of the Shortcuts page, built fresh because a panel is consumed per render.
fn shortcut_states() -> Vec<(&'static str, ShortcutPanel)> {
    use crate::actions::{ActionId, Chord};
    use eframe::egui::Key as K;
    vec![
        ("capturing", ShortcutPanel::waiting_for(ActionId::Record)),
        (
            "reserved",
            ShortcutPanel::reserved(ActionId::Record, Chord::key(K::Enter)),
        ),
        (
            "conflict",
            ShortcutPanel::conflicting(ActionId::Record, Chord::key(K::S), ActionId::Snapshot),
        ),
        ("reset all", ShortcutPanel::asking_reset_all()),
    ]
}

/// Every pending state of the Shortcuts page at the narrowest dialog, in both languages and
/// themes: the dashed "Press a key" cell, a reserved key, a conflict with its two buttons and the
/// reset-all question. A rebound action also shows its Reset button.
#[test]
fn the_shortcuts_page_fits_while_capturing_and_while_asking() {
    use crate::actions::{ActionId, Chord, Keymap};
    use eframe::egui::Key as K;

    let _restore = RestoreLang;
    let mut s = setup(Status::Off);
    let mut map = Keymap::default();
    map.bind(ActionId::Record, Chord::ctrl(K::R));
    s.state.settings.shortcuts = map.to_config();
    let mut all = Vec::new();
    for n in 0..shortcut_states().len() {
        for lang in [Lang::Vi, Lang::En] {
            for mode in [ThemeMode::Dark, ThemeMode::Light] {
                for width in [MIN_W, DEFAULT_W] {
                    let (name, panel) = shortcut_states().remove(n);
                    let f = render_with(&s, SettingsSection::Shortcuts, width, lang, mode, panel);
                    let want = match name {
                        "conflict" => crate::i18n::shortcut_use_here("S"),
                        "reset all" => crate::i18n::t(Key::ShortcutResetAllAsk).to_owned(),
                        _ => crate::i18n::t(Key::ShortcutPressKey).to_owned(),
                    };
                    assert!(
                        f.texts.iter().any(|t| t.s.contains(&want)),
                        "[{name} {lang:?} {width}] {want:?} was not painted in {:?}",
                        f.texts.iter().map(|t| t.s.as_str()).collect::<Vec<_>>()
                    );
                    for d in defects(&f, width) {
                        all.push(format!("[{name} {lang:?} {mode:?} {width}] {d}"));
                    }
                }
            }
        }
    }
    assert!(
        all.is_empty(),
        "{} defects:
{}",
        all.len(),
        all.join(
            "
"
        )
    );
}
