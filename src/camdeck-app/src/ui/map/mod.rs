//! The one Map screen (ADR-0070, ADR-0078 S1): the site map with the areas as zones, and the
//! helpers it uses.

pub(crate) mod a11y;
mod escape;
mod screen;
pub(crate) mod side;
pub mod sketch;
pub(crate) mod view;
pub(crate) mod zone_bar;
pub(crate) mod zones;

pub use escape::install;
pub(crate) use escape::{editor, forget_any_text_owner, forget_text_owner, placing, take};
pub use screen::show;
