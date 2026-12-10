//! The one Map screen (ADR-0070): the area sketch before a build, the built map with the areas
//! as zones after it, and the helpers they share.

pub(crate) mod a11y;
mod escape;
mod screen;
pub(crate) mod side;
pub mod sketch;
pub(crate) mod zone_bar;
pub(crate) mod zones;

pub use escape::install;
pub use screen::show;
