//! Validation of an area name typed into the new-area bar or the inline rename editor.

use camdeck_config::areas::clean_area_name;

use crate::i18n::{self, Key};
use crate::state::AppState;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NameError {
    Empty,
    Duplicate,
}

pub(crate) fn validate_name(
    state: &AppState,
    raw: &str,
    ignore_id: Option<&str>,
) -> Result<String, NameError> {
    let Some(clean) = clean_area_name(raw) else {
        return Err(NameError::Empty);
    };
    if state.area_name_taken(&clean, ignore_id) {
        return Err(NameError::Duplicate);
    }
    Ok(clean)
}

pub(crate) fn name_error_text(err: NameError) -> &'static str {
    match err {
        NameError::Empty => i18n::t(Key::AreasNameEmpty),
        NameError::Duplicate => i18n::t(Key::AreasNameDuplicate),
    }
}
