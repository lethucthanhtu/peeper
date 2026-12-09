//! Helpers the MCP connect and shortcut tests share: a headless window with the app's fonts and
//! styles, and what a headless frame painted.

use eframe::egui::{self, Color32, Rect};

/// A headless context with the app's fonts and styles.
pub(crate) fn app_ctx() -> egui::Context {
    let ctx = egui::Context::default();
    crate::i18n::install_fonts(&ctx);
    super::super::theme::install(&ctx);
    ctx
}

/// A kittest window drawing `app` over `state`, with the app's fonts and styles in place before
/// the first frame (a Vietnamese caption has no glyph in egui's default font).
pub(crate) fn app_harness_with<'a, S>(
    state: S,
    app: impl FnMut(&mut egui::Ui, &mut S) + 'a,
) -> egui_kittest::Harness<'a, S> {
    egui_kittest::Harness::builder()
        .with_context_setup(|ctx| {
            crate::i18n::install_fonts(ctx);
            super::super::theme::install(ctx);
        })
        .build_ui_state(app, state)
}

/// [`app_harness_with`] for a window that keeps no state.
pub(crate) fn app_harness<'a>(
    mut app: impl FnMut(&mut egui::Ui) + 'a,
) -> egui_kittest::Harness<'a> {
    app_harness_with((), move |ui, ()| app(ui))
}

/// A secret store that holds `token` as the MCP HTTP token.
pub(crate) fn store_with_token(
    token: &str,
) -> std::sync::Arc<dyn camdeck_core::secret::SecretStore> {
    use camdeck_core::ids::CredentialRef;
    use camdeck_core::secret::{InMemorySecretStore, SecretStore};
    let store = InMemorySecretStore::new();
    let _ = store.set(
        &CredentialRef::new(crate::mcp_http::TOKEN_REF),
        &secrecy::SecretString::from(token.to_owned()),
    );
    std::sync::Arc::new(store)
}

/// Every filled rectangle of a frame as (fill, rect), nested shapes flattened.
pub(crate) fn filled_rects(out: &egui::FullOutput) -> Vec<(Color32, Rect)> {
    fn walk(shape: &egui::Shape, rects: &mut Vec<(Color32, Rect)>) {
        match shape {
            egui::Shape::Rect(r) => rects.push((r.fill, r.rect)),
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| walk(s, rects)),
            _ => {}
        }
    }
    let mut rects = Vec::new();
    out.shapes.iter().for_each(|c| walk(&c.shape, &mut rects));
    rects
}
