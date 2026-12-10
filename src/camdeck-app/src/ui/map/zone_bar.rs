//! The bar above the built map for the zone the owner picked: rename its area, or close the bar.
//! Deleting an area stays in Settings > Areas, the list editor.

use camdeck_config::areas::MAX_AREA_NAME_CHARS;
use eframe::egui::{self, RichText, accesskit::Role};

use super::a11y::set_a11y;
use super::sketch::name::{NameError, name_error_text, validate_name};
use crate::i18n::{self, Key};
use crate::sitemap::zones::Zone;
use crate::state::{AppState, Msg};
use crate::ui::theme::{self, ButtonKind, space, text};

/// The widest the name field gets, pixels.
const FIELD_W: f32 = 220.0;

/// The picked zone and its rename draft, kept between frames.
#[derive(Debug)]
pub struct ZoneEdit {
    area_id: String,
    draft: String,
    error: Option<NameError>,
    /// Move the keyboard focus to the name field on the next frame (just after the pick).
    focus: bool,
    /// The zone that opened the bar: it gets the focus back when the bar closes.
    opener: egui::Id,
    /// The name field, once drawn: Escape typed in it closes the bar.
    field: Option<egui::Id>,
}

impl ZoneEdit {
    /// Picks `zone`, opened from the zone widget `opener`, with its current name as the draft.
    pub(crate) fn new(zone: &Zone, opener: egui::Id) -> Self {
        Self {
            area_id: zone.area_id.clone(),
            draft: zone.name.clone(),
            error: None,
            focus: true,
            opener,
            field: None,
        }
    }

    /// The config id of the picked area.
    pub(crate) fn area_id(&self) -> &str {
        &self.area_id
    }
}

/// Closes the bar and gives the focus back to the zone that opened it.
fn close(ctx: &egui::Context, edit: &mut Option<ZoneEdit>) {
    if let Some(ed) = edit.take() {
        super::zones::focus_later(ctx, ed.opener);
    }
}

/// With a zone picked, Escape closes its bar first; the next Escape closes the map. An open
/// popup or another focused field keeps its Escape.
pub(crate) fn escape(ctx: &egui::Context, state: &AppState, edit: &mut Option<ZoneEdit>) {
    let Some(ed) = edit.as_ref() else {
        return;
    };
    if state.dialogs.open.is_none() && super::escape::take(ctx, ed.field) {
        close(ctx, edit);
    }
}

/// Shows the bar for the picked zone, if any. Clears `edit` when the owner closes the bar or the
/// area is gone.
pub(crate) fn show(
    ui: &mut egui::Ui,
    state: &AppState,
    edit: &mut Option<ZoneEdit>,
    msgs: &mut Vec<Msg>,
) {
    let Some(ed) = edit.as_mut() else {
        return;
    };
    let Some(area) = state.areas().iter().find(|a| a.id == ed.area_id) else {
        *edit = None;
        return;
    };
    let picked = ed.area_id.as_str();
    let pal = theme::palette();
    let mut open = true;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = space::SM;
        ui.label(
            RichText::new(i18n::t(Key::MapCameraArea))
                .font(theme::font_semibold(text::BODY_SM))
                .color(pal.text),
        );
        let field = ui.add(
            egui::TextEdit::singleline(&mut ed.draft)
                .id_salt("map.zone.rename")
                .char_limit(MAX_AREA_NAME_CHARS)
                .desired_width(FIELD_W),
        );
        set_a11y(
            ui,
            &field,
            Role::TextInput,
            &i18n::areas_rename_a11y(&area.name),
            None,
        );
        ed.field = Some(field.id);
        if std::mem::take(&mut ed.focus) {
            field.request_focus();
        }
        if field.changed() {
            ed.error = None;
        }
        let submitted = theme::text_edit_enter(ui, &field);
        let save = theme::add_button(ui, ButtonKind::Primary, i18n::t(Key::Save), true);
        if save.clicked() || submitted {
            match validate_name(state, &ed.draft, Some(picked)) {
                Ok(name) if name != area.name => msgs.push(Msg::RenameArea {
                    id: picked.to_owned(),
                    name,
                }),
                Ok(_) => {}
                Err(e) => ed.error = Some(e),
            }
        }
        if theme::add_button(ui, ButtonKind::Ghost, i18n::t(Key::Close), true).clicked() {
            open = false;
        }
    });
    // An assertive live region that stays mounted while the bar is open, so a screen reader
    // announces the error as soon as it appears.
    let error = ed.error.map(name_error_text).unwrap_or_default();
    let label = ui.label(
        RichText::new(error)
            .font(theme::font(text::CAPTION))
            .color(pal.danger),
    );
    ui.ctx().accesskit_node_builder(label.id, |node| {
        node.set_live(egui::accesskit::Live::Assertive);
    });
    if !open {
        close(ui.ctx(), edit);
    }
}
