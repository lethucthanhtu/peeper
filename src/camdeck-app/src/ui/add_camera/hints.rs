//! Plain-language helpers of the Add camera dialog: brand names for the preset keys and the tips
//! shown when a scan finds nothing.

use eframe::egui::{self, RichText};

use crate::i18n::{self, Key};
use crate::ui::theme;

/// What the brand list and the Finish summary show for a preset key. A key this app does not know
/// (a preset added later) is shown as it is rather than hidden.
pub(super) fn brand_name(key: &str) -> &str {
    match key {
        "ezviz-h8c" => i18n::t(Key::AddCamBrandEzviz),
        "dahua-imou" => i18n::t(Key::AddCamBrandImou),
        super::GENERIC => i18n::t(Key::AddCamBrandGeneric),
        other => other,
    }
}

/// The reasons a scan can come back empty, in the order a person would check them.
pub(super) const SCAN_TIPS: [Key; 4] = [
    Key::AddCamScanTipNetwork,
    Key::AddCamScanTipPower,
    Key::AddCamScanTipOnvif,
    Key::AddCamScanTipVpn,
];

/// The heading and the tips under an empty or failed scan.
pub(super) fn scan_tips(ui: &mut egui::Ui) {
    let p = theme::palette();
    ui.add_space(theme::space::XS);
    ui.label(
        RichText::new(i18n::t(Key::AddCamScanTipsHeading))
            .font(theme::font(theme::text::BODY_SM))
            .strong()
            .color(p.text),
    );
    for tip in SCAN_TIPS {
        ui.label(
            RichText::new(format!("\u{2022} {}", i18n::t(tip)))
                .font(theme::font(theme::text::BODY_SM))
                .color(p.text_muted),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use camdeck_lan::presets::presets;

    #[test]
    fn every_known_preset_has_a_brand_name_that_is_not_its_key() {
        for p in presets() {
            let key = p.key.as_str();
            assert_ne!(brand_name(key), key, "{key} shows its raw key");
        }
    }

    #[test]
    fn an_unknown_key_is_shown_as_it_is() {
        assert_eq!(brand_name("acme-9000"), "acme-9000");
    }
}
