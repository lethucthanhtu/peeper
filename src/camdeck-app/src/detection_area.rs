//! Detection area state: the per-tile overlay and the area editor (ADR-0023).
//!
//! Pure, like [`crate::cam_settings`]: `composition/detection_area.rs` runs the reads and
//! writes and reports back. The editor never writes cell by cell: Save sends the whole grid
//! once, and the area in the overlay only changes to what the camera confirmed.

use std::collections::HashMap;

use camdeck_core::area::DetectionArea;
use camdeck_core::error::Error;
use camdeck_core::ids::DeviceId;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AreaMsg {
    /// Shows or hides the tile's detection area overlay.
    Toggle(DeviceId),
    /// The area read from the device.
    Read(DeviceId, Result<DetectionArea, Error>),
    /// Opens the editor for the device (reads the area first).
    Edit(DeviceId),
    /// Sets one cell of the editor's draft.
    Paint { row: u8, col: u8, on: bool },
    /// Sets every cell of the editor's draft.
    Fill(bool),
    /// Writes the draft to the camera.
    Save,
    /// Result of write `u64`: the area now in effect.
    Saved(DeviceId, u64, Result<DetectionArea, Error>),
    /// Closes the editor without writing.
    Close,
}

/// Side effects requested by [`AreaState::update`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AreaOut {
    /// Read the device's area.
    Read(DeviceId),
    /// Write the whole area; `u64` tags the reply.
    Set(DeviceId, DetectionArea, u64),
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
    /// The area the camera has, as last read or confirmed.
    pub original: Option<DetectionArea>,
    /// The user's edits.
    pub draft: Option<DetectionArea>,
    pub phase: EditorPhase,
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
        self.editable() && self.draft != self.original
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
                    original: None,
                    draft: None,
                    phase: EditorPhase::Loading,
                });
                vec![AreaOut::Read(id)]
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
                }
                Vec::new()
            }
            AreaMsg::Fill(on) => {
                if let Some(ed) = self.editor.as_mut().filter(|e| e.editable())
                    && let Some(draft) = ed.draft.as_mut()
                {
                    draft.fill(on);
                    ed.phase = EditorPhase::Ready;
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
                // A write in flight keeps the window open so its result is seen.
                if !self
                    .editor
                    .as_ref()
                    .is_some_and(|e| matches!(e.phase, EditorPhase::Saving(_)))
                {
                    self.editor = None;
                }
                Vec::new()
            }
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
