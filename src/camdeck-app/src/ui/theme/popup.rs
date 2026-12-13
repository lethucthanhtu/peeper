//! Popup surface tokens: the fill, outline and footer strip every popup window shares, native
//! viewport or embedded (`docs/design/popups.md`).
//!
//! The surface colour lives in [`popup_surface`] alone, so the whole app can go back to the old
//! `bg_panel` surface by changing one line.

use eframe::egui::{Color32, Frame, Stroke};

use super::Palette;

/// The fill behind a popup's header and body.
pub fn popup_surface(p: &Palette) -> Color32 {
    p.bg_raised
}

/// The 1 px hairline around a popup, the same for a native and an embedded window.
pub fn popup_stroke(p: &Palette) -> Stroke {
    Stroke::new(1.0, p.border)
}

/// The fill of the footer strip under a popup's body.
pub fn popup_footer_fill(p: &Palette) -> Color32 {
    p.bg_panel
}

/// A frame with the popup surface and outline. Callers add the radius, margin and shadow their
/// window needs.
pub fn popup_frame(p: &Palette) -> Frame {
    Frame::new().fill(popup_surface(p)).stroke(popup_stroke(p))
}

#[cfg(test)]
mod tests;
