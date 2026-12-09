//! The empty states of the notification list.

use super::*;

/// Why the notification list has nothing to show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum EmptyReason {
    /// No alarm has been received at all.
    NoAlarms,
    /// There are alarms, but the camera, kind or category filter hides all of them.
    Filtered,
}

/// Tells an empty inbox from one that a filter emptied.
pub(super) fn empty_reason(state: &AppState) -> EmptyReason {
    if state.notifications.alarms.is_empty() {
        EmptyReason::NoAlarms
    } else {
        EmptyReason::Filtered
    }
}

/// One sentence on why the list is empty, and the action that helps: open the settings when
/// nothing ever arrived, or drop the filters when they hide everything.
pub(super) fn show_empty(
    ui: &mut egui::Ui,
    reason: EmptyReason,
    ui_state: &mut NotificationsUiState,
    msgs: &mut Vec<Msg>,
) {
    let pal = theme::palette();
    ui.add_space(space::XL);
    ui.vertical_centered(|ui| {
        let (text, action) = match reason {
            EmptyReason::NoAlarms => (Key::NotificationsEmptyHint, Key::ActSettings),
            EmptyReason::Filtered => (Key::NotificationsEmptyFiltered, Key::SideFilterClear),
        };
        ui.label(
            RichText::new(i18n::t(text))
                .font(theme::font(text::BODY))
                .color(pal.text_muted),
        );
        ui.add_space(space::SM);
        if theme::icon_text_button(ui, ButtonKind::Secondary, None, i18n::t(action), true, true)
            .clicked()
        {
            match reason {
                EmptyReason::NoAlarms => msgs.push(Msg::OpenSettings),
                EmptyReason::Filtered => {
                    ui_state.category = NotifCategory::All;
                    msgs.push(Msg::FilterAlarmsCamera(None));
                    msgs.push(Msg::FilterAlarmsKind(None));
                }
            }
        }
    });
    ui.add_space(space::XL);
}
