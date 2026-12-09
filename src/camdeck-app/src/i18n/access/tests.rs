use eframe::egui;
use egui::accesskit::NodeId;

use super::*;

/// The language of the root accessibility node after one frame in `lang`.
fn root_language(lang: Lang) -> Option<String> {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
        announce_language(ui.ctx(), lang);
    });
    out.textures_delta.clear();
    let update = out.platform_output.accesskit_update?;
    let root = NodeId::from(egui::accesskit_root_id().value());
    update
        .nodes
        .into_iter()
        .find(|(id, _)| *id == root)
        .and_then(|(_, node)| node.language().map(str::to_owned))
}

#[test]
fn the_tags_are_bcp47() {
    assert_eq!(language_tag(Lang::Vi), "vi");
    assert_eq!(language_tag(Lang::En), "en");
}

#[test]
fn the_window_node_tells_screen_readers_the_language() {
    assert_eq!(root_language(Lang::Vi).as_deref(), Some("vi"));
    assert_eq!(root_language(Lang::En).as_deref(), Some("en"));
}
