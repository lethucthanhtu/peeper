//! Browse… for the clip folder: one folder pick in flight, kept in egui's temp data.
//!
//! The dialog is drawn from a pure view of [`crate::clip::ClipState`], so the pick (a receiver)
//! cannot live there. It lives beside the context instead and hands the chosen folder back as
//! text for [`crate::clip::ClipMsg::SetDir`].

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use eframe::egui;

use crate::ui::folder_picker::{self, FolderPicker, PickOutcome, PickSlot};

/// The folder dialog and the pick it has open.
struct Browse {
    slot: PickSlot,
    picker: Arc<dyn FolderPicker>,
}

/// Shared handle: egui temp data must be `Clone + Send + Sync`, and a pick's receiver is not
/// `Sync` on its own.
#[derive(Clone)]
struct Shared(Arc<Mutex<Browse>>);

impl Default for Shared {
    fn default() -> Self {
        Shared(Arc::new(Mutex::new(Browse {
            slot: PickSlot::default(),
            picker: folder_picker::native(),
        })))
    }
}

fn shared(ctx: &egui::Context) -> Shared {
    let id = egui::Id::unique(("camdeck.clip_export", "browse"));
    ctx.data_mut(|d| d.get_temp_mut_or_insert_with(id, Shared::default).clone())
}

fn with<R>(ctx: &egui::Context, f: impl FnOnce(&mut Browse) -> R) -> Option<R> {
    let shared = shared(ctx);
    let mut guard = shared.0.lock().ok()?;
    Some(f(&mut guard))
}

/// Where the folder dialog opens: the typed folder when it is an absolute path.
fn start_folder(typed: &str) -> Option<PathBuf> {
    let p = Path::new(typed.trim());
    p.is_absolute().then(|| p.to_path_buf())
}

/// True while the folder dialog is open, so Browse… can be disabled.
pub fn busy(ctx: &egui::Context) -> bool {
    with(ctx, |b| b.slot.busy()).unwrap_or(false)
}

/// Opens the folder dialog on the typed folder. Ignored while one is already open.
pub fn start(ctx: &egui::Context, typed: &str) {
    let start = start_folder(typed);
    with(ctx, |b| b.slot.start(b.picker.clone(), start, ctx));
}

/// The folder the user chose since the last call, as text for the folder field. A cancel gives
/// `None` and leaves the field alone.
pub fn take(ctx: &egui::Context) -> Option<String> {
    match with(ctx, |b| b.slot.poll())?? {
        PickOutcome::Picked(path) => Some(path.display().to_string()),
        PickOutcome::Cancelled => None,
    }
}

/// Forgets a pick in flight; the dialog went away without waiting for it.
pub fn abandon(ctx: &egui::Context) {
    with(ctx, |b| b.slot.abandon());
}

/// Replaces the folder dialog (a test double stands in for the Windows one).
#[cfg(test)]
pub fn use_picker(ctx: &egui::Context, picker: Arc<dyn FolderPicker>) {
    with(ctx, |b| b.picker = picker);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dialog_opens_on_the_typed_folder_only_when_it_is_absolute() {
        let abs = std::env::temp_dir();
        assert_eq!(
            start_folder(&format!("  {}  ", abs.display())),
            Some(abs.clone())
        );
        assert_eq!(start_folder("Clips"), None);
        assert_eq!(start_folder("  "), None);
    }
}
