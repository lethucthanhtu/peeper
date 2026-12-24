//! Finding a camera's grid page and the messages that turn to it.

use camdeck_config::model::Layout as GridLayout;
use camdeck_core::ids::DeviceId;

use crate::state::Msg;

/// The page that shows `id`, if it is in the layout.
pub fn page_of(layout: &GridLayout, id: &DeviceId) -> Option<usize> {
    layout
        .pages
        .iter()
        .position(|p| p.iter().flatten().any(|d| d == id))
}

/// The page messages that move from `from` to `to`.
pub fn page_steps(from: usize, to: usize) -> Vec<Msg> {
    if to >= from {
        (from..to).map(|_| Msg::NextPage).collect()
    } else {
        (to..from).map(|_| Msg::PrevPage).collect()
    }
}
