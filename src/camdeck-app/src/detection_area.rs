//! Detection area state: the per-tile overlay and the area editor (ADR-0027).
//!
//! Pure, like [`crate::cam_settings`]: `composition/detection_area.rs` runs the reads and
//! writes and reports back. The editor never writes cell by cell: Save sends the whole grid
//! once, and the area in the overlay only changes to what the camera confirmed.

use std::collections::HashMap;

use camdeck_core::area::{DetectionArea, DetectionZone};
use camdeck_core::error::Error;
use camdeck_core::ids::{DeviceId, PresetId};

/// Grid of a preset area when the camera's own grid is not known yet (the EZVIZ motion grid).
const DEFAULT_ROWS: u8 = 18;
const DEFAULT_COLS: u8 = 22;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AreaMsg {
    /// Shows or hides the tile's detection area overlay.
    Toggle(DeviceId),
    /// The area read from the device.
    Read(DeviceId, Result<DetectionArea, Error>),
    /// Opens the editor for the device (reads the area first).
    Edit(DeviceId),
    /// Opens the editor on the Peeper-side area of one preset. The reducer fills `saved` from
    /// the config; nothing is read from or written to the camera.
    EditPreset {
        id: DeviceId,
        preset: PresetId,
        saved: Option<DetectionArea>,
    },
    /// Sets one cell of the editor's draft.
    Paint { row: u8, col: u8, on: bool },
    /// Sets every cell of the editor's draft.
    Fill(bool),
    /// Writes the draft to the camera.
    Save,
    /// Result of write `u64`: the area now in effect.
    Saved(DeviceId, u64, Result<DetectionArea, Error>),
    /// Asks to close the editor: it closes at once, or first asks to discard unsaved edits.
    Close,
    /// Closes the editor and drops the unsaved edits (the answer to "Discard changes?").
    Discard,
    /// Withdraws the "Discard changes?" question and goes back to editing.
    KeepEditing,
}

/// Side effects requested by [`AreaState::update`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AreaOut {
    /// Read the device's area.
    Read(DeviceId),
    /// Write the whole area; `u64` tags the reply.
    Set(DeviceId, DetectionArea, u64),
    /// Keep the area of one preset in the config (local detection only).
    SetPreset(DeviceId, PresetId, DetectionArea),
}

/// What the editor is doing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditorPhase {
    /// Reading the area from the camera.
    Loading,
    /// The read failed: nothing to edit.
    ReadFailed(Error),
    /// The draft can be edited.
    Ready,
    /// Write `u64` is in flight.
    Saving(u64),
    /// The camera confirmed the draft.
    Saved,
    /// The write failed; the draft is kept so the user can retry.
    SaveFailed(Error),
}

/// The open area editor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Editor {
    pub id: DeviceId,
    /// The preset whose local area is edited; `None` edits the camera's own area.
    pub preset: Option<PresetId>,
    /// The area the camera has, as last read or confirmed.
    pub original: Option<DetectionArea>,
    /// The user's edits.
    pub draft: Option<DetectionArea>,
    pub phase: EditorPhase,
    /// Close was asked while edits were unsaved: the footer asks "Discard changes?".
    pub confirm_discard: bool,
}

impl Editor {
    /// The draft can be painted.
    #[must_use]
    pub fn editable(&self) -> bool {
        self.draft.is_some()
            && matches!(
                self.phase,
                EditorPhase::Ready | EditorPhase::Saved | EditorPhase::SaveFailed(_)
            )
    }

    /// The draft differs from the camera's area and can be saved.
    #[must_use]
    pub fn can_save(&self) -> bool {
        self.editable() && self.dirty()
    }

    /// The draft has edits that are not on the camera yet.
    #[must_use]
    pub fn dirty(&self) -> bool {
        self.draft.is_some() && self.draft != self.original
    }

    /// The editor waits for the camera.
    #[must_use]
    pub fn busy(&self) -> bool {
        matches!(self.phase, EditorPhase::Loading | EditorPhase::Saving(_))
    }
}

/// The overlay of one tile.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Overlay {
    shown: bool,
    area: Option<DetectionArea>,
    error: Option<Error>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AreaState {
    overlays: HashMap<DeviceId, Overlay>,
    editor: Option<Editor>,
    seq: u64,
}

impl AreaState {
    /// Whether the tile's overlay is switched on.
    #[must_use]
    pub fn shown(&self, id: &DeviceId) -> bool {
        self.overlays.get(id).is_some_and(|o| o.shown)
    }

    /// The area to draw over the tile: only while shown and once read.
    #[must_use]
    pub fn overlay(&self, id: &DeviceId) -> Option<&DetectionArea> {
        self.overlays
            .get(id)
            .filter(|o| o.shown)
            .and_then(|o| o.area.as_ref())
    }

    /// Why the shown overlay has no area.
    #[must_use]
    pub fn overlay_error(&self, id: &DeviceId) -> Option<&Error> {
        self.overlays
            .get(id)
            .filter(|o| o.shown)
            .and_then(|o| o.error.as_ref())
    }

    #[must_use]
    pub fn editor(&self) -> Option<&Editor> {
        self.editor.as_ref()
    }

    /// Drops everything known about a removed or edited camera.
    pub fn forget(&mut self, id: &DeviceId) {
        self.overlays.remove(id);
        if self.editor.as_ref().is_some_and(|e| &e.id == id) {
            self.editor = None;
        }
    }

    /// Closes the editor when it shows the area of a deleted preset.
    pub fn forget_preset(&mut self, id: &DeviceId, preset: &PresetId) {
        if self
            .editor
            .as_ref()
            .is_some_and(|e| &e.id == id && e.preset.as_ref() == Some(preset))
        {
            self.editor = None;
        }
    }

    /// An empty grid shaped like the camera's area, as far as it is known.
    fn camera_shape(&self, id: &DeviceId) -> Option<DetectionArea> {
        let known = self
            .editor
            .as_ref()
            .filter(|e| &e.id == id && e.preset.is_none())
            .and_then(|e| e.original.as_ref())
            .or_else(|| self.overlays.get(id).and_then(|o| o.area.as_ref()));
        let (rows, cols) = known.map_or((DEFAULT_ROWS, DEFAULT_COLS), |a| (a.rows(), a.cols()));
        DetectionArea::new(DetectionZone::Motion, rows, cols).ok()
    }

    pub fn update(&mut self, msg: AreaMsg) -> Vec<AreaOut> {
        match msg {
            AreaMsg::Toggle(id) => {
                let o = self.overlays.entry(id.clone()).or_default();
                o.shown = !o.shown;
                // Read on every switch-on, so the overlay shows what the camera has now.
                if o.shown {
                    o.error = None;
                    vec![AreaOut::Read(id)]
                } else {
                    Vec::new()
                }
            }
            AreaMsg::Read(id, result) => {
                let o = self.overlays.entry(id.clone()).or_default();
                match &result {
                    Ok(area) => {
                        o.area = Some(area.clone());
                        o.error = None;
                    }
                    Err(e) => o.error = Some(e.clone()),
                }
                if let Some(ed) = self.editor.as_mut().filter(|e| e.id == id)
                    && ed.phase == EditorPhase::Loading
                {
                    match result {
                        Ok(area) => {
                            ed.original = Some(area.clone());
                            ed.draft = Some(area);
                            ed.phase = EditorPhase::Ready;
                        }
                        Err(e) => ed.phase = EditorPhase::ReadFailed(e),
                    }
                }
                Vec::new()
            }
            AreaMsg::Edit(id) => {
                // A write in flight keeps its editor; its reply still lands in the overlay.
                if self.editor.as_ref().is_some_and(Editor::busy) {
                    return Vec::new();
                }
                self.editor = Some(Editor {
                    id: id.clone(),
                    preset: None,
                    original: None,
                    draft: None,
                    phase: EditorPhase::Loading,
                    confirm_discard: false,
                });
                vec![AreaOut::Read(id)]
            }
            AreaMsg::EditPreset { id, preset, saved } => {
                if self.editor.as_ref().is_some_and(Editor::busy) {
                    return Vec::new();
                }
                // A preset without an area watches the whole picture: start from a full grid
                // shaped like the camera's own area, so switching between them lines up.
                let Some(area) = saved.or_else(|| {
                    let mut full = self.camera_shape(&id)?;
                    full.fill(true);
                    Some(full)
                }) else {
                    return Vec::new();
                };
                self.editor = Some(Editor {
                    id,
                    preset: Some(preset),
                    original: Some(area.clone()),
                    draft: Some(area),
                    phase: EditorPhase::Ready,
                    confirm_discard: false,
                });
                Vec::new()
            }
            AreaMsg::Paint { row, col, on } => {
                if let Some(ed) = self.editor.as_mut().filter(|e| e.editable())
                    && let Some(draft) = ed.draft.as_mut()
                    && draft.get(row, col) != on
                    && row < draft.rows()
                    && col < draft.cols()
                {
                    draft.set(row, col, on);
                    ed.phase = EditorPhase::Ready;
                    ed.confirm_discard = false;
                }
                Vec::new()
            }
            AreaMsg::Fill(on) => {
                if let Some(ed) = self.editor.as_mut().filter(|e| e.editable())
                    && let Some(draft) = ed.draft.as_mut()
                {
                    draft.fill(on);
                    ed.phase = EditorPhase::Ready;
                    ed.confirm_discard = false;
                }
                Vec::new()
            }
            AreaMsg::Save => {
                let Some(ed) = self.editor.as_mut().filter(|e| e.can_save()) else {
                    return Vec::new();
                };
                let Some(draft) = ed.draft.clone() else {
                    return Vec::new();
                };
                // A preset area lives in the config: the write cannot fail or lag.
                ed.confirm_discard = false;
                if let Some(preset) = ed.preset.clone() {
                    ed.original = Some(draft.clone());
                    ed.phase = EditorPhase::Saved;
                    return vec![AreaOut::SetPreset(ed.id.clone(), preset, draft)];
                }
                self.seq += 1;
                ed.phase = EditorPhase::Saving(self.seq);
                vec![AreaOut::Set(ed.id.clone(), draft, self.seq)]
            }
            AreaMsg::Saved(id, seq, result) => {
                let ours = self
                    .editor
                    .as_mut()
                    .filter(|e| e.id == id && e.phase == EditorPhase::Saving(seq));
                match result {
                    Ok(area) => {
                        if let Some(o) = self.overlays.get_mut(&id) {
                            o.area = Some(area.clone());
                            o.error = None;
                        }
                        if let Some(ed) = ours {
                            ed.original = Some(area.clone());
                            ed.draft = Some(area);
                            ed.phase = EditorPhase::Saved;
                        }
                        Vec::new()
                    }
                    Err(e) => {
                        if let Some(ed) = ours {
                            ed.phase = EditorPhase::SaveFailed(e);
                        }
                        // The bridge restores the previous area on a failed write; re-read
                        // so the overlay shows what the camera really has.
                        if self.shown(&id) {
                            vec![AreaOut::Read(id)]
                        } else {
                            Vec::new()
                        }
                    }
                }
            }
            AreaMsg::Close => {
                match self.editor.as_mut() {
                    Some(ed) if ed.dirty() && !ed.busy() => ed.confirm_discard = true,
                    _ => self.close_editor(),
                }
                Vec::new()
            }
            AreaMsg::Discard => {
                self.close_editor();
                Vec::new()
            }
            AreaMsg::KeepEditing => {
                if let Some(ed) = self.editor.as_mut() {
                    ed.confirm_discard = false;
                }
                Vec::new()
            }
        }
    }

    /// Closes the editor. A write in flight keeps the window open so its result is seen.
    fn close_editor(&mut self) {
        if !self
            .editor
            .as_ref()
            .is_some_and(|e| matches!(e.phase, EditorPhase::Saving(_)))
        {
            self.editor = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use camdeck_core::area::DetectionZone;

    use super::*;

    fn a() -> DeviceId {
        DeviceId::lan("a")
    }

    fn area(cells: &str) -> DetectionArea {
        DetectionArea::from_cells(DetectionZone::Motion, 2, 3, cells).unwrap()
    }

    fn timeout() -> Error {
        Error::Timeout
    }

    #[test]
    fn toggle_reads_and_shows_the_area() {
        let mut s = AreaState::default();
        assert_eq!(s.update(AreaMsg::Toggle(a())), [AreaOut::Read(a())]);
        assert!(s.shown(&a()));
        assert_eq!(s.overlay(&a()), None, "nothing to draw before the read");
        s.update(AreaMsg::Read(a(), Ok(area("110000"))));
        assert_eq!(s.overlay(&a()), Some(&area("110000")));
        assert_eq!(s.update(AreaMsg::Toggle(a())), []);
        assert!(!s.shown(&a()));
        assert_eq!(s.overlay(&a()), None);
        // A failed read keeps the last area but reports the error.
        s.update(AreaMsg::Toggle(a()));
        s.update(AreaMsg::Read(a(), Err(timeout())));
        assert_eq!(s.overlay_error(&a()), Some(&timeout()));
    }

    #[test]
    fn editor_loads_paints_and_saves_the_whole_grid() {
        let mut s = AreaState::default();
        assert_eq!(s.update(AreaMsg::Edit(a())), [AreaOut::Read(a())]);
        assert!(s.editor().unwrap().busy());
        // Painting before the read is ignored.
        s.update(AreaMsg::Paint {
            row: 0,
            col: 0,
            on: true,
        });
        s.update(AreaMsg::Read(a(), Ok(area("000000"))));
        let ed = s.editor().unwrap();
        assert_eq!(ed.phase, EditorPhase::Ready);
        assert!(!ed.can_save(), "nothing changed yet");
        s.update(AreaMsg::Paint {
            row: 1,
            col: 2,
            on: true,
        });
        // Outside the grid: ignored.
        s.update(AreaMsg::Paint {
            row: 5,
            col: 0,
            on: true,
        });
        assert_eq!(
            s.editor().unwrap().draft.as_ref().unwrap().cells_string(),
            "000001"
        );
        assert_eq!(
            s.update(AreaMsg::Save),
            [AreaOut::Set(a(), area("000001"), 1)]
        );
        assert_eq!(s.editor().unwrap().phase, EditorPhase::Saving(1));
        // No second write while one is in flight, and no edits.
        assert_eq!(s.update(AreaMsg::Save), []);
        s.update(AreaMsg::Fill(true));
        assert_eq!(
            s.editor().unwrap().draft.as_ref().unwrap().cells_string(),
            "000001"
        );
        s.update(AreaMsg::Saved(a(), 1, Ok(area("000001"))));
        let ed = s.editor().unwrap();
        assert_eq!(ed.phase, EditorPhase::Saved);
        assert_eq!(ed.original, Some(area("000001")));
        assert!(!ed.can_save());
    }

    #[test]
    fn failed_save_keeps_the_draft_and_the_confirmed_overlay() {
        let mut s = AreaState::default();
        s.update(AreaMsg::Toggle(a()));
        s.update(AreaMsg::Read(a(), Ok(area("111111"))));
        s.update(AreaMsg::Edit(a()));
        s.update(AreaMsg::Read(a(), Ok(area("111111"))));
        s.update(AreaMsg::Fill(false));
        s.update(AreaMsg::Save);
        // The overlay keeps the camera's area while the write runs.
        assert_eq!(s.overlay(&a()), Some(&area("111111")));
        let out = s.update(AreaMsg::Saved(a(), 1, Err(timeout())));
        assert_eq!(out, [AreaOut::Read(a())], "re-read what the camera has");
        let ed = s.editor().unwrap();
        assert_eq!(ed.phase, EditorPhase::SaveFailed(timeout()));
        assert_eq!(ed.draft, Some(area("000000")));
        assert!(ed.can_save(), "retry");
        assert_eq!(s.overlay(&a()), Some(&area("111111")));
        // A later read does not overwrite the draft.
        s.update(AreaMsg::Read(a(), Ok(area("111111"))));
        assert_eq!(s.editor().unwrap().draft, Some(area("000000")));
        // Painting clears the failure.
        s.update(AreaMsg::Paint {
            row: 0,
            col: 0,
            on: true,
        });
        assert_eq!(s.editor().unwrap().phase, EditorPhase::Ready);
    }

    #[test]
    fn read_failure_and_close() {
        let mut s = AreaState::default();
        s.update(AreaMsg::Edit(a()));
        s.update(AreaMsg::Read(a(), Err(timeout())));
        let ed = s.editor().unwrap();
        assert_eq!(ed.phase, EditorPhase::ReadFailed(timeout()));
        assert!(!ed.editable());
        assert_eq!(s.update(AreaMsg::Save), []);
        s.update(AreaMsg::Close);
        assert!(s.editor().is_none());
    }

    /// An editor opened on a camera whose area is `000000`, with one cell painted.
    fn dirty_editor() -> AreaState {
        let mut s = AreaState::default();
        s.update(AreaMsg::Edit(a()));
        s.update(AreaMsg::Read(a(), Ok(area("000000"))));
        s.update(AreaMsg::Paint {
            row: 0,
            col: 0,
            on: true,
        });
        s
    }

    #[test]
    fn closing_with_unsaved_edits_asks_first() {
        let mut s = dirty_editor();
        assert!(s.editor().unwrap().dirty());
        s.update(AreaMsg::Close);
        let ed = s.editor().expect("still open");
        assert!(ed.confirm_discard, "asks 'Discard changes?'");
        assert!(ed.dirty(), "edits kept");
    }

    #[test]
    fn closing_without_edits_closes_at_once() {
        let mut s = AreaState::default();
        s.update(AreaMsg::Edit(a()));
        s.update(AreaMsg::Read(a(), Ok(area("000000"))));
        assert!(!s.editor().unwrap().dirty());
        s.update(AreaMsg::Close);
        assert!(s.editor().is_none());
    }

    #[test]
    fn keep_editing_dismisses_the_question_and_discard_closes() {
        let mut s = dirty_editor();
        s.update(AreaMsg::Close);
        s.update(AreaMsg::KeepEditing);
        let ed = s.editor().expect("still open");
        assert!(!ed.confirm_discard && ed.dirty());
        s.update(AreaMsg::Close);
        s.update(AreaMsg::Discard);
        assert!(s.editor().is_none());
    }

    #[test]
    fn painting_or_saving_withdraws_the_question() {
        let mut s = dirty_editor();
        s.update(AreaMsg::Close);
        s.update(AreaMsg::Fill(true));
        assert!(!s.editor().unwrap().confirm_discard);
        s.update(AreaMsg::Close);
        s.update(AreaMsg::Save);
        assert!(!s.editor().unwrap().confirm_discard);
    }

    #[test]
    fn a_saved_editor_is_not_dirty() {
        let mut s = dirty_editor();
        s.update(AreaMsg::Save);
        s.update(AreaMsg::Saved(a(), 1, Ok(area("100000"))));
        assert!(!s.editor().unwrap().dirty());
        s.update(AreaMsg::Close);
        assert!(s.editor().is_none(), "nothing left to lose");
    }

    #[test]
    fn a_failed_save_still_counts_as_unsaved() {
        let mut s = dirty_editor();
        s.update(AreaMsg::Save);
        s.update(AreaMsg::Saved(a(), 1, Err(timeout())));
        s.update(AreaMsg::Close);
        assert!(s.editor().unwrap().confirm_discard);
    }

    #[test]
    fn discard_waits_for_a_write_like_close() {
        let mut s = dirty_editor();
        s.update(AreaMsg::Save);
        s.update(AreaMsg::Discard);
        assert!(s.editor().is_some(), "the write is in flight");
    }

    #[test]
    fn retry_after_a_failed_read_reads_again() {
        let mut s = AreaState::default();
        s.update(AreaMsg::Edit(a()));
        s.update(AreaMsg::Read(a(), Err(timeout())));
        assert_eq!(s.update(AreaMsg::Edit(a())), [AreaOut::Read(a())]);
        assert_eq!(s.editor().unwrap().phase, EditorPhase::Loading);
        s.update(AreaMsg::Read(a(), Ok(area("000000"))));
        assert_eq!(s.editor().unwrap().phase, EditorPhase::Ready);
    }

    #[test]
    fn close_waits_for_a_write_and_stale_replies_are_ignored() {
        let mut s = AreaState::default();
        s.update(AreaMsg::Toggle(a()));
        s.update(AreaMsg::Edit(a()));
        s.update(AreaMsg::Read(a(), Ok(area("000000"))));
        s.update(AreaMsg::Fill(true));
        s.update(AreaMsg::Save);
        s.update(AreaMsg::Close);
        assert!(s.editor().is_some(), "the write is in flight");
        // Another write's reply does not finish this one.
        s.update(AreaMsg::Saved(a(), 7, Ok(area("000000"))));
        assert_eq!(s.editor().unwrap().phase, EditorPhase::Saving(1));
        s.update(AreaMsg::Saved(a(), 1, Ok(area("111111"))));
        assert_eq!(s.overlay(&a()), Some(&area("111111")));
        s.update(AreaMsg::Close);
        assert!(s.editor().is_none());
    }

    fn edit_preset(preset: &str, saved: Option<DetectionArea>) -> AreaMsg {
        AreaMsg::EditPreset {
            id: a(),
            preset: PresetId::new(preset),
            saved,
        }
    }

    #[test]
    fn a_preset_area_is_edited_locally_without_touching_the_camera() {
        let mut s = AreaState::default();
        // The camera's grid is known from the overlay: a new preset area takes its shape, all on.
        s.update(AreaMsg::Toggle(a()));
        s.update(AreaMsg::Read(a(), Ok(area("010000"))));
        assert_eq!(s.update(edit_preset("1", None)), [], "no camera read");
        let ed = s.editor().unwrap();
        assert_eq!(ed.preset, Some(PresetId::new("1")));
        assert_eq!(ed.phase, EditorPhase::Ready);
        let full = ed.draft.clone().unwrap();
        assert_eq!((full.rows(), full.cols(), full.active_count()), (2, 3, 6));
        assert!(!ed.can_save(), "a full grid is what the preset already has");
        s.update(AreaMsg::Paint {
            row: 0,
            col: 0,
            on: false,
        });
        let out = s.update(AreaMsg::Save);
        let [AreaOut::SetPreset(id, preset, saved)] = out.as_slice() else {
            panic!("{out:?}");
        };
        assert_eq!((id, preset), (&a(), &PresetId::new("1")));
        assert_eq!(saved.cells_string(), "011111");
        // Saved at once: nothing is in flight, so the editor can close or switch.
        let ed = s.editor().unwrap();
        assert_eq!(ed.phase, EditorPhase::Saved);
        assert!(!ed.busy() && !ed.can_save());
        // A saved area opens as it was kept.
        s.update(edit_preset("2", Some(area("100000"))));
        assert_eq!(s.editor().unwrap().draft, Some(area("100000")));
        // Back to the camera default: the camera's area is read again.
        assert_eq!(s.update(AreaMsg::Edit(a())), [AreaOut::Read(a())]);
        assert_eq!(s.editor().unwrap().preset, None);
    }

    #[test]
    fn a_preset_area_without_a_known_camera_grid_uses_the_default_grid() {
        let mut s = AreaState::default();
        s.update(edit_preset("1", None));
        let draft = s.editor().unwrap().draft.clone().unwrap();
        assert_eq!((draft.rows(), draft.cols()), (DEFAULT_ROWS, DEFAULT_COLS));
        assert_eq!(
            draft.active_count(),
            usize::from(DEFAULT_ROWS) * usize::from(DEFAULT_COLS)
        );
    }

    #[test]
    fn a_camera_write_in_flight_keeps_its_editor_and_a_deleted_preset_closes_its_own() {
        let mut s = AreaState::default();
        s.update(AreaMsg::Edit(a()));
        s.update(AreaMsg::Read(a(), Ok(area("000000"))));
        s.update(AreaMsg::Fill(true));
        s.update(AreaMsg::Save);
        s.update(edit_preset("1", None));
        assert_eq!(s.editor().unwrap().preset, None, "the write is in flight");
        s.update(AreaMsg::Saved(a(), 1, Ok(area("111111"))));
        s.update(edit_preset("1", None));
        s.forget_preset(&a(), &PresetId::new("2"));
        assert!(s.editor().is_some(), "another preset");
        s.forget_preset(&a(), &PresetId::new("1"));
        assert!(s.editor().is_none());
    }

    #[test]
    fn forget_drops_overlay_and_editor() {
        let mut s = AreaState::default();
        s.update(AreaMsg::Toggle(a()));
        s.update(AreaMsg::Edit(a()));
        s.forget(&a());
        assert!(!s.shown(&a()));
        assert!(s.editor().is_none());
    }
}
