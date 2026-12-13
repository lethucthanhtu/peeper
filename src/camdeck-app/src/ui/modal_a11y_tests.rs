//! Every kind of popup window `modal.rs` opens reaches the screen-reader layer with its title and
//! its content (ADR-0065). The popup is drawn as a real viewport pass, the way eframe runs an
//! immediate viewport, with a recording platform in place of the OS. The same passes check that
//! every popup window paints the shared popup surface and footer strip (H-dialogs-03).

use std::cell::{Cell, RefCell};

use eframe::egui::{Align2, ViewportInfo, epaint::ClippedShape};

use super::*;
use crate::popup_a11y::test_support::{Call, Fake};
use crate::popup_a11y::{self, PopupA11y};

/// The window handle the fake platform is given for every popup.
const HWND: isize = 7;

thread_local! {
    /// The shapes the last immediate viewport pass on this thread painted.
    static VIEWPORT_SHAPES: RefCell<Vec<ClippedShape>> = const { RefCell::new(Vec::new()) };
}

/// A context that opens popups as native viewports: each one is run as a pass of its own
/// viewport, as eframe does, and the screen-reader layer is on for it.
fn native_context(fake: &Fake) -> egui::Context {
    let ctx = egui::Context::default();
    install_look(&ctx);
    ctx.set_embed_viewports(false);
    ctx.add_plugin(PopupA11y::new(fake.clone()));
    ctx.enable_accesskit();
    egui::Context::set_immediate_viewport_renderer(|ctx, viewport| {
        let id = viewport.ids.this;
        let mut ui_cb = viewport.viewport_ui_cb;
        let input = egui::RawInput {
            viewport_id: id,
            viewports: std::iter::once((id, ViewportInfo::default())).collect(),
            ..egui::RawInput::default()
        };
        let mut out = ctx.run_ui(input, |ui| ui_cb(ui));
        out.textures_delta.clear();
        VIEWPORT_SHAPES.with(|s| *s.borrow_mut() = out.shapes);
    });
    ctx
}

/// The styles and fonts the popup chrome expects.
fn install_look(ctx: &egui::Context) {
    crate::i18n::install_fonts(ctx);
    theme::install(ctx);
}

/// Runs a root pass that draws one popup of `kind` through `draw`, with the popup window
/// registered at [`HWND`] under `title`. Returns what the platform saw of that popup.
fn open_popup(
    kind: &str,
    title: &str,
    draw: impl FnOnce(&egui::Context, &mut PopupManager),
) -> Vec<Call> {
    let fake = Fake::default();
    let ctx = native_context(&fake);
    assert!(popup_a11y::sync(&ctx, popup_viewport_id(kind), HWND, title));
    let mut mgr = PopupManager::default();
    mgr.begin_frame(&BTreeMap::new(), false, false);
    let mut root = egui::RawInput::default();
    root.viewports
        .insert(egui::ViewportId::ROOT, ViewportInfo::default());
    let mut draw = Some(draw);
    let mut out = ctx.run_ui(root, |_ui| {
        if let Some(draw) = draw.take() {
            draw(&ctx, &mut mgr);
        }
    });
    out.textures_delta.clear();
    fake.calls()
}

/// Asserts the popup's tree reached its own window and holds its title and its `Save` button.
fn assert_exposed(calls: &[Call], title: &str) {
    let labels = calls
        .iter()
        .find_map(|c| match c {
            Call::Update(HWND, labels) => Some(labels),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no tree reached the popup window: {calls:?}"));
    for want in [title, "Save"] {
        assert!(
            labels.iter().flatten().any(|l| l == want),
            "{want:?} missing from {labels:?}"
        );
    }
}

fn save_button(ui: &mut egui::Ui) {
    let _ = ui.button("Save");
}

fn panel_spec<'a>(kind: &'a str, title: &'a str) -> PanelSpec<'a> {
    PanelSpec {
        id: egui::Id::unique(("camdeck.test", kind)),
        kind,
        title,
        anchor: Align2::RIGHT_TOP,
        offset: Vec2::ZERO,
        preferred_width: 420.0,
        default_height: 480.0,
    }
}

#[test]
fn a_dialog_window_exposes_its_title_and_content() {
    let calls = open_popup("dialog", "Dialog title", |ctx, mgr| {
        let spec = ModalSpec::new(
            egui::Id::unique(("camdeck.test", "dialog")),
            "dialog",
            "Dialog title",
        );
        let _ = show_window(
            ctx,
            mgr,
            spec,
            &mut (),
            |ui, _| save_button(ui),
            |_, _, _| {},
        );
    });
    assert_exposed(&calls, "Dialog title");
}

#[test]
fn an_anchored_panel_window_exposes_its_title_and_content() {
    let calls = open_popup("panel", "Panel title", |ctx, mgr| {
        let _ = show_anchored_panel(
            ctx,
            mgr,
            panel_spec("panel", "Panel title"),
            &mut (),
            |_, _| {},
            |ui, _, ()| save_button(ui),
        );
    });
    assert_exposed(&calls, "Panel title");
}

#[test]
fn a_hearth_panel_window_exposes_its_title_and_content() {
    let calls = open_popup("hearth", "Hearth title", |ctx, mgr| {
        let _ = show_hearth_panel(
            ctx,
            mgr,
            panel_spec("hearth", "Hearth title"),
            None,
            false,
            &mut (),
            |_, _| {},
            |_, _| {},
            |ui, _, ()| save_button(ui),
        );
    });
    assert_exposed(&calls, "Hearth title");
}

#[test]
fn a_lightbox_window_exposes_its_title_and_content() {
    let calls = open_popup("lightbox", "Lightbox title", |ctx, mgr| {
        let spec = ModalSpec::new(
            egui::Id::unique(("camdeck.test", "lightbox")),
            "lightbox",
            "Lightbox title",
        );
        let _ = show_lightbox_viewport(ctx, mgr, spec, &mut (), |ui, _, _| {
            save_button(ui);
            false
        });
    });
    assert_exposed(&calls, "Lightbox title");
}

/// Draws one popup through `draw`, as a native viewport or embedded in the main window, and
/// returns the shapes painted for it, in the dark theme where the surface and the panel fill differ.
/// Several passes run: a new window is laid out invisibly on its first pass, then fades in.
fn popup_shapes(
    native: bool,
    mut draw: impl FnMut(&egui::Context, &mut PopupManager),
) -> Vec<ClippedShape> {
    theme::set_mode(theme::ThemeMode::Dark);
    let ctx = if native {
        native_context(&Fake::default())
    } else {
        let ctx = egui::Context::default();
        install_look(&ctx);
        ctx
    };
    let mut mgr = PopupManager::default();
    let mut shapes = Vec::new();
    for _ in 0..12 {
        VIEWPORT_SHAPES.with(|s| s.borrow_mut().clear());
        mgr.begin_frame(&BTreeMap::new(), false, false);
        let mut out = ctx.run_ui(egui::RawInput::default(), |_ui| draw(&ctx, &mut mgr));
        out.textures_delta.clear();
        shapes = if native {
            VIEWPORT_SHAPES.with(|s| s.take())
        } else {
            out.shapes
        };
    }
    shapes
}

/// Every filled rectangle among `shapes`, nested ones included, without shadows.
fn filled_rects(shapes: &[ClippedShape]) -> Vec<(Rect, egui::Color32)> {
    fn walk(shape: &egui::Shape, out: &mut Vec<(Rect, egui::Color32)>) {
        match shape {
            egui::Shape::Rect(r) if r.blur_width == 0.0 && r.fill.a() > 0 => {
                out.push((r.rect, r.fill));
            }
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    shapes.iter().for_each(|c| walk(&c.shape, &mut out));
    out
}

/// The fill of the largest filled rectangle that is not the modal scrim: the window surface.
fn surface_fill(shapes: &[ClippedShape]) -> egui::Color32 {
    let scrim = theme::palette().scrim_modal;
    filled_rects(shapes)
        .into_iter()
        .filter(|(_, fill)| *fill != scrim)
        .max_by(|a, b| a.0.area().total_cmp(&b.0.area()))
        .map(|(_, fill)| fill)
        .expect("the popup paints a surface")
}

fn draw_dialog(ctx: &egui::Context, mgr: &mut PopupManager, ok: &Cell<Rect>) {
    let spec = ModalSpec::new(
        egui::Id::unique(("camdeck.test", "dialog")),
        "dialog",
        "Dialog",
    );
    let _ = show_window(
        ctx,
        mgr,
        spec,
        &mut (),
        |ui, _| save_button(ui),
        |ui, _, _| ok.set(ui.button("OK").rect),
    );
}

#[test]
fn every_popup_window_paints_the_popup_surface() {
    let pal = theme::dark();
    assert_ne!(
        theme::popup_surface(pal),
        pal.bg_panel,
        "the check needs distinct fills"
    );
    for native in [true, false] {
        let ok = Cell::new(Rect::NOTHING);
        let dialog = popup_shapes(native, |ctx, mgr| draw_dialog(ctx, mgr, &ok));
        let anchored = popup_shapes(native, |ctx, mgr| {
            let _ = show_anchored_panel(
                ctx,
                mgr,
                panel_spec("panel", "Panel"),
                &mut (),
                |_, _| {},
                |ui, _, ()| save_button(ui),
            );
        });
        let hearth = popup_shapes(native, |ctx, mgr| {
            let _ = show_hearth_panel(
                ctx,
                mgr,
                panel_spec("hearth", "Hearth"),
                None,
                false,
                &mut (),
                |_, _| {},
                |_, _| {},
                |ui, _, ()| save_button(ui),
            );
        });
        for (name, shapes) in [
            ("dialog", dialog),
            ("anchored", anchored),
            ("hearth", hearth),
        ] {
            assert_eq!(
                surface_fill(&shapes),
                theme::popup_surface(pal),
                "{name} (native: {native})"
            );
        }
    }
}

#[test]
fn a_dialog_footer_sits_on_the_footer_strip() {
    let pal = theme::dark();
    assert_ne!(theme::popup_footer_fill(pal), theme::popup_surface(pal));
    for native in [true, false] {
        let ok = Cell::new(Rect::NOTHING);
        let shapes = popup_shapes(native, |ctx, mgr| draw_dialog(ctx, mgr, &ok));
        let button = ok.get().expand(8.0);
        assert!(
            filled_rects(&shapes)
                .iter()
                .any(|(r, fill)| *fill == theme::popup_footer_fill(pal) && r.contains_rect(button)),
            "no footer strip around the footer buttons (native: {native})"
        );
    }
}
