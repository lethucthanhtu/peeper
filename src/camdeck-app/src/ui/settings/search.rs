//! Settings search (UX-11): a box above the tab list that finds a setting by name in any tab and
//! jumps to that tab.
//!
//! The index lists `(tab, label key)` pairs and no text of its own, so a row is found by the words
//! it shows in the current language and a renamed label can never go out of date. While the box
//! holds text the content pane lists the matching rows instead of a page; clicking one (or pressing
//! Enter for the first) opens its tab and clears the box.

use eframe::egui::{self, RichText};

use super::SettingsSection;
use crate::i18n::{self, Key};
use crate::ui::theme::{self, ButtonKind, size, space, text};

/// One entry per setting people look for: the tab it is on and the key of the label it shows there.
/// Order is the tab order, so results read like the rail.
pub(super) const INDEX: &[(SettingsSection, Key)] = &[
    (SettingsSection::Appearance, Key::SettingsLanguage),
    (SettingsSection::Appearance, Key::SettingsTheme),
    (SettingsSection::Appearance, Key::SettingsAccent),
    (SettingsSection::Appearance, Key::SettingsSystemTitleBar),
    (SettingsSection::Appearance, Key::SettingsPopupsOnTop),
    (SettingsSection::Appearance, Key::SettingsReduceMotion),
    (SettingsSection::Accounts, Key::SyncCloudSwitchTitle),
    (SettingsSection::Accounts, Key::SettingsAdvancedBridges),
    (SettingsSection::Areas, Key::SettingsAreas),
    (SettingsSection::Storage, Key::RecordDir),
    (SettingsSection::Storage, Key::SettingsSnapshotsDir),
    (SettingsSection::Storage, Key::SettingsDataDir),
    (SettingsSection::Video, Key::SettingsEco),
    (SettingsSection::Video, Key::SettingsDecode),
    (SettingsSection::Video, Key::SettingsDecodeAdapter),
    (SettingsSection::Video, Key::SettingsSharperZoom),
    (SettingsSection::Video, Key::SettingsMuteWhileTalking),
    (
        SettingsSection::Notifications,
        Key::SettingsNotificationsEnabled,
    ),
    (
        SettingsSection::Notifications,
        Key::SettingsNotificationsDnd,
    ),
    (
        SettingsSection::Notifications,
        Key::SettingsNotificationsDndStart,
    ),
    (
        SettingsSection::Notifications,
        Key::SettingsNotificationsDndEnd,
    ),
    (
        SettingsSection::Notifications,
        Key::SettingsNotificationsCameras,
    ),
    (
        SettingsSection::Notifications,
        Key::SettingsNotificationsKinds,
    ),
    (
        SettingsSection::Notifications,
        Key::SettingsNotificationsAtStartup,
    ),
    (SettingsSection::Gamepad, Key::SettingsGamepad),
    (SettingsSection::Shortcuts, Key::SettingsShortcuts),
    (SettingsSection::Detection, Key::SettingsDetection),
    (SettingsSection::Startup, Key::SettingsRunOnStartup),
    (SettingsSection::Startup, Key::SettingsStartMinimized),
    (SettingsSection::Startup, Key::SettingsCloseToTray),
    (SettingsSection::Startup, Key::SettingsAutoUpdates),
    (SettingsSection::Startup, Key::SettingsAutoDownload),
    (SettingsSection::Advanced, Key::SettingsLogLevel),
    (SettingsSection::Advanced, Key::McpAssistantsTitle),
    (SettingsSection::Advanced, Key::SettingsMcpAllow),
    (SettingsSection::Advanced, Key::SettingsMcpControl),
    (SettingsSection::Advanced, Key::McpConfirmation),
];

/// The rows whose label or tab name contain every word of `query`, ignoring case, in index order.
/// An empty query finds nothing.
pub(super) fn find(query: &str) -> Vec<(SettingsSection, Key)> {
    let query = query.to_lowercase();
    let words: Vec<&str> = query.split_whitespace().collect();
    if words.is_empty() {
        return Vec::new();
    }
    INDEX
        .iter()
        .copied()
        .filter(|&(section, key)| {
            let haystack = format!("{} {}", i18n::t(key), section.label()).to_lowercase();
            words.iter().all(|word| haystack.contains(word))
        })
        .collect()
}

/// What the search box holds. A jump clears it.
#[derive(Debug, Default)]
pub(super) struct SearchState {
    pub(super) query: String,
}

impl SearchState {
    /// Whether the content pane shows results instead of a page.
    pub(super) fn is_active(&self) -> bool {
        !self.query.trim().is_empty()
    }

    /// Draws the box at the top of the tab list. Enter jumps to the first match, if any.
    pub(super) fn show_box(&mut self, ui: &mut egui::Ui) -> Option<SettingsSection> {
        let name = i18n::t(Key::SettingsSearchHint);
        let edit = ui.add(
            egui::TextEdit::singleline(&mut self.query)
                .id_salt("camdeck.settings.search")
                .hint_text(name)
                .desired_width(f32::INFINITY)
                .min_size(egui::vec2(0.0, size::INPUT_H_SM)),
        );
        ui.ctx().accesskit_node_builder(edit.id, |node| {
            node.set_label(name.to_owned());
        });
        let jump = theme::text_edit_enter(ui, &edit)
            .then(|| find(&self.query).first().map(|&(section, _)| section))
            .flatten();
        self.finish(jump)
    }

    /// Draws the matching rows in the content pane. Returns the tab of the row that was clicked.
    pub(super) fn show_results(&mut self, ui: &mut egui::Ui) -> Option<SettingsSection> {
        let hits = find(&self.query);
        let palette = theme::palette();
        if hits.is_empty() {
            let none = ui.add(
                egui::Label::new(
                    RichText::new(i18n::t(Key::SettingsSearchNone))
                        .font(theme::font(text::BODY))
                        .color(palette.text_muted),
                )
                .wrap(),
            );
            ui.ctx().accesskit_node_builder(none.id, |node| {
                node.set_live(egui::accesskit::Live::Polite);
            });
            return None;
        }
        let mut jump = None;
        for (section, key) in hits {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = space::SM;
                if theme::add_button(ui, ButtonKind::Ghost, i18n::t(key), true).clicked() {
                    jump = Some(section);
                }
                ui.label(
                    RichText::new(section.label())
                        .font(theme::font(text::BODY_SM))
                        .color(palette.text_muted),
                );
            });
        }
        self.finish(jump)
    }

    /// Clears the box when a jump happens, so the page the user asked for shows.
    fn finish(&mut self, jump: Option<SettingsSection>) -> Option<SettingsSection> {
        if jump.is_some() {
            self.query.clear();
        }
        jump
    }
}
