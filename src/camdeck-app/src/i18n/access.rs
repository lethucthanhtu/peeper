//! Tells screen readers which language the window is written in, so they pick the right voice.

use eframe::egui;

use super::Lang;

#[cfg(test)]
mod tests;

/// The BCP 47 tag of `lang`.
pub fn language_tag(lang: Lang) -> &'static str {
    match lang {
        Lang::Vi => "vi",
        Lang::En => "en",
    }
}

/// Sets the language of the window's accessibility node; every text below it inherits it.
/// Does nothing while no screen reader is attached.
pub fn announce_language(ctx: &egui::Context, lang: Lang) {
    ctx.accesskit_node_builder(egui::accesskit_root_id(), |node| {
        node.set_language(language_tag(lang));
    });
}
