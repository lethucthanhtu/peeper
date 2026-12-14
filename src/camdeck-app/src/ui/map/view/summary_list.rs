//! The map said as a list, for a screen reader: one item per camera chip, in the order Tab
//! reaches them. It is visually hidden and takes no Tab stop of its own; the chips are the stops.

use eframe::egui::{self, Id, Rect, Sense, Vec2, accesskit::Role};

use crate::i18n::map::map2d_edit as say;
use crate::ui::map::a11y::set_a11y;

/// Adds the list at `canvas`'s corner. `cameras` are in keyboard order: each camera's name, said as
/// the item, and its chip's full screen-reader name, said as the item's description.
pub(crate) fn show(ui: &mut egui::Ui, canvas: Rect, cameras: &[(String, String)]) {
    if cameras.is_empty() {
        return;
    }
    let corner = Rect::from_min_size(canvas.min, Vec2::ZERO);
    let list = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(("map2d", "summary", "list"))
            .max_rect(corner)
            .accessibility_role(Role::List)
            .accessibility_label(say::summary_list()),
    );
    for (i, (name, spoken)) in cameras.iter().enumerate() {
        let item = list.interact(corner, Id::unique(("map2d", "summary", i)), Sense::hover());
        set_a11y(&list, &item, Role::ListItem, name, Some(spoken));
        list.ctx()
            .accesskit_node_builder(item.id, |node| node.set_size_of_set(cameras.len()));
    }
}
