//! Settings > Appearance: theme, accent, language, window chrome and motion.

use eframe::egui::{self, RichText};

use camdeck_config::model::{AccentPref, LanguagePref, ThemePref};

use crate::i18n::{self, Key};
use crate::state::{AppState, Msg};
use crate::ui::icons::Icon;
use crate::ui::theme::{self, space, text};

/// The Hearth labelled accent swatches in `AccentPref::ALL` order (visual = Tab order).
pub(super) fn accent_swatches(ui: &mut egui::Ui, current: AccentPref) -> Option<AccentPref> {
    let mut picked = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(10.0, 8.0);
        for pref in AccentPref::ALL {
            let short = i18n::accent_short_label(pref);
            let full = i18n::accent_pref_label(pref);
            if theme::accent_swatch_labeled(ui, pref, pref == current, short, full).clicked()
                && pref != current
            {
                picked = Some(pref);
            }
        }
    });
    picked
}

pub(super) fn appearance_section(ui: &mut egui::Ui, state: &AppState, msgs: &mut Vec<Msg>) {
    theme::settings_group(ui, |ui| {
        // 1. Theme segmented control (Light / Dark / Auto)
        let theme_opts = [
            (ThemePref::Light, Some(Icon::Sun), i18n::t(Key::ThemeLight)),
            (ThemePref::Dark, Some(Icon::Moon), i18n::t(Key::ThemeDark)),
            (ThemePref::System, None, i18n::t(Key::ThemeSystem)),
        ];
        let theme_w = theme::segmented_width(
            ui,
            &[
                (Some(Icon::Sun), i18n::t(Key::ThemeLight)),
                (Some(Icon::Moon), i18n::t(Key::ThemeDark)),
                (None, i18n::t(Key::ThemeSystem)),
            ],
        );
        if let Some(pref) = theme::settings_row_fit(
            ui,
            i18n::t(Key::SettingsTheme),
            Some(i18n::t(Key::SettingsThemeHintSystem)),
            theme_w,
            |ui, _rev| {
                theme::segmented_control_named(
                    ui,
                    "camdeck.settings.theme",
                    i18n::t(Key::SettingsTheme),
                    Some(state.settings.theme),
                    &theme_opts,
                )
            },
        ) {
            msgs.push(Msg::SetTheme(pref));
        }

        theme::settings_divider(ui);

        // 2. Accent colour: stacked row with labelled swatches + live preview box
        ui.add_space(space::XS);
        ui.vertical(|ui| {
            let p = theme::palette();
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.label(
                RichText::new(i18n::t(Key::SettingsAccent))
                    .font(theme::font(text::BODY))
                    .color(p.text),
            );
            ui.label(
                RichText::new(i18n::t(Key::SettingsAccentHint))
                    .font(theme::font(text::CAPTION))
                    .color(p.text_muted),
            );
        });
        ui.add_space(space::SM);
        if let Some(pref) = accent_swatches(ui, state.settings.accent) {
            msgs.push(Msg::SetAccent(pref));
        }
        ui.add_space(space::SM);
        theme::accent_preview_box(
            ui,
            i18n::t(Key::SettingsAccentPreviewSelected),
            i18n::t(Key::SettingsAccentPreviewNote),
        );
        ui.add_space(space::XS);

        theme::settings_divider(ui);

        // 3. Language segmented control (Vietnamese / English / System)
        let lang_opts = [
            (LanguagePref::Vi, None, i18n::t(Key::LangVi)),
            (LanguagePref::En, None, i18n::t(Key::LangEn)),
            (LanguagePref::System, None, i18n::t(Key::LangSystem)),
        ];
        let lang_w = theme::segmented_width(
            ui,
            &[
                (None, i18n::t(Key::LangVi)),
                (None, i18n::t(Key::LangEn)),
                (None, i18n::t(Key::LangSystem)),
            ],
        );
        if let Some(pref) = theme::settings_row_fit(
            ui,
            i18n::t(Key::SettingsLanguage),
            None,
            lang_w,
            |ui, _rev| {
                theme::segmented_control_named(
                    ui,
                    "camdeck.settings.language",
                    i18n::t(Key::SettingsLanguage),
                    Some(state.settings.language),
                    &lang_opts,
                )
            },
        ) {
            msgs.push(Msg::SetLanguage(pref));
        }

        theme::settings_divider(ui);

        // 4. Existing window chrome toggles
        let mut system_title_bar = state.settings.system_title_bar;
        if theme::toggle_row(
            ui,
            i18n::t(Key::SettingsSystemTitleBar),
            None,
            &mut system_title_bar,
        )
        .changed()
        {
            msgs.push(Msg::SetSystemTitleBar(system_title_bar));
        }
        theme::settings_divider(ui);
        let mut popups_on_top = state.settings.popups_on_top;
        if theme::toggle_row(
            ui,
            i18n::t(Key::SettingsPopupsOnTop),
            Some(i18n::t(Key::SettingsPopupsOnTopHint)),
            &mut popups_on_top,
        )
        .changed()
        {
            msgs.push(Msg::SetPopupsOnTop(popups_on_top));
        }
        theme::settings_divider(ui);
        let mut reduce_motion = state.settings.reduce_motion;
        if theme::toggle_row(
            ui,
            i18n::t(Key::SettingsReduceMotion),
            Some(i18n::t(Key::SettingsReduceMotionHint)),
            &mut reduce_motion,
        )
        .changed()
        {
            msgs.push(Msg::SetReduceMotion(reduce_motion));
        }
    });
}
