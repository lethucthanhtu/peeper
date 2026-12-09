//! "Save to file" for the recovery code: the user picks a folder, one plain-text file lands in it.
//!
//! Both halves sit behind a seam so tests never open a dialog or touch the real disk: the folder
//! comes from a [`FolderPicker`] (blocking, so it runs on [`PickSlot`]'s worker thread) and the
//! file from a [`CodeWriter`]. Privacy: neither the code nor the chosen folder is ever logged.

use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::Path;
use std::sync::Arc;

use eframe::egui;

use super::super::folder_picker::{self, FolderPicker, PickOutcome, PickSlot};
use crate::sync_flow::RecoveryText;

/// The file name; a clash gets `-2`, `-3`, ... so an older code is never overwritten.
const FILE_STEM: &str = "peeper-recovery-code";
/// How many names to try before giving up.
const NAME_TRIES: u32 = 9;

/// Writes the recovery code into a folder the user chose.
pub(super) trait CodeWriter: Send + Sync {
    /// Writes `text` as a new file in `dir`. Never replaces a file that is already there.
    fn write(&self, dir: &Path, text: &str) -> io::Result<()>;
}

/// The real disk.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct FsCodeWriter;

impl CodeWriter for FsCodeWriter {
    fn write(&self, dir: &Path, text: &str) -> io::Result<()> {
        for n in 1..=NAME_TRIES {
            let name = if n == 1 {
                format!("{FILE_STEM}.txt")
            } else {
                format!("{FILE_STEM}-{n}.txt")
            };
            match OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(dir.join(name))
            {
                Ok(mut file) => {
                    file.write_all(text.as_bytes())?;
                    return file.sync_all();
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e),
            }
        }
        Err(io::Error::from(io::ErrorKind::AlreadyExists))
    }
}

/// How the last "Save to file" ended.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum SaveResult {
    /// Nothing asked yet, or the user cancelled the folder dialog.
    #[default]
    Idle,
    /// The file is written.
    Saved,
    /// The file could not be written.
    Failed,
}

/// One "Save to file" in progress or finished, with the seams it needs.
pub(super) struct SaveCode {
    pick: PickSlot,
    picker: Arc<dyn FolderPicker>,
    writer: Arc<dyn CodeWriter>,
    /// How the last try ended; the card says it.
    pub(super) result: SaveResult,
}

impl Default for SaveCode {
    fn default() -> Self {
        Self::with(folder_picker::native(), Arc::new(FsCodeWriter))
    }
}

impl SaveCode {
    /// Uses `picker` and `writer` instead of the real dialog and disk.
    pub(super) fn with(picker: Arc<dyn FolderPicker>, writer: Arc<dyn CodeWriter>) -> Self {
        Self {
            pick: PickSlot::default(),
            picker,
            writer,
            result: SaveResult::Idle,
        }
    }

    /// True while the folder dialog is open.
    pub(super) fn busy(&self) -> bool {
        self.pick.busy()
    }

    /// Opens the folder dialog. Call it on the frame of the click, so the window in front owns it.
    pub(super) fn begin(&mut self, ctx: &egui::Context) {
        self.result = SaveResult::Idle;
        self.pick.start(self.picker.clone(), None, ctx);
    }

    /// Takes a finished folder answer and writes `code` there. A cancel changes nothing.
    pub(super) fn poll(&mut self, code: &RecoveryText) {
        if let Some(PickOutcome::Picked(dir)) = self.pick.poll() {
            let text = format!("{}\n", code.reveal());
            self.result = match self.writer.write(&dir, &text) {
                Ok(()) => SaveResult::Saved,
                Err(e) => {
                    // The kind only: the message can hold the folder path.
                    tracing::warn!(kind = ?e.kind(), "recovery code file not written");
                    SaveResult::Failed
                }
            };
        }
    }

    /// Drops a pick in flight and the last result: the code is no longer on screen.
    pub(super) fn reset(&mut self) {
        self.pick.abandon();
        self.result = SaveResult::Idle;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_holds_the_code_and_a_second_save_keeps_the_first() {
        let dir = tempfile::tempdir().expect("tempdir");
        FsCodeWriter
            .write(dir.path(), "AAAA-BBBB\n")
            .expect("first write");
        FsCodeWriter
            .write(dir.path(), "CCCC-DDDD\n")
            .expect("second write");
        let first = std::fs::read_to_string(dir.path().join("peeper-recovery-code.txt"));
        let second = std::fs::read_to_string(dir.path().join("peeper-recovery-code-2.txt"));
        assert_eq!(first.expect("first file"), "AAAA-BBBB\n");
        assert_eq!(second.expect("second file"), "CCCC-DDDD\n");
    }

    #[test]
    fn a_missing_folder_is_an_error_not_a_panic() {
        let dir = tempfile::tempdir().expect("tempdir");
        let gone = dir.path().join("nope");
        assert!(FsCodeWriter.write(&gone, "X\n").is_err());
    }
}
