//! Tray "Snapshot all" while the window is hidden in the tray. Each live camera's snapshot is
//! taken as usual, and each result also queues its in-app toast for when the window is back.
//! Nothing of the app is on screen meanwhile, so one Windows toast then reports how many
//! snapshots were saved and where. [`one`] saves a single snapshot the usual way.

use std::path::PathBuf;

use camdeck_core::ids::DeviceId;
use tokio::task::JoinSet;

use super::runtime::{Notifier, Runtime};
use super::snapshot;
use crate::i18n;
use crate::state::{AppState, BannerKind};

pub(super) fn run(rt: &Runtime, state: &AppState, ids: Vec<DeviceId>, dir: PathBuf, n: Notifier) {
    let shots: Vec<_> = ids
        .into_iter()
        .filter_map(|id| {
            let h = rt.tiles.handles.get(&id).cloned()?;
            Some((h, state.display_name(&id)))
        })
        .collect();
    if shots.is_empty() {
        return;
    }
    let total = shots.len();
    rt.handle.spawn(async move {
        let mut tasks = JoinSet::new();
        for (h, name) in shots {
            let (dir, n) = (dir.clone(), n.clone());
            tasks.spawn(async move {
                match snapshot(&h, &name, &dir).await {
                    Ok(path) => {
                        n.banner(BannerKind::Success, i18n::snapshot_saved(&path));
                        true
                    }
                    Err(e) => {
                        n.banner(BannerKind::Error, i18n::snapshot_failed(&e));
                        false
                    }
                }
            });
        }
        let saved = tasks.join_all().await.into_iter().filter(|ok| *ok).count();
        let xml = crate::notify_toast::toast_xml(
            i18n::t(i18n::Key::TraySnapshotAll),
            &i18n::tray_snapshots_saved(saved, total),
            &dir.display().to_string(),
            None,
        );
        if let Err(e) = crate::notify_toast::show_toast(&xml, None) {
            tracing::warn!(error = %e, "showing the snapshot toast failed");
        }
    });
}

/// Saves one snapshot of `id` into `dir` and reports where it went.
pub(super) fn one(rt: &Runtime, state: &AppState, id: DeviceId, dir: PathBuf, n: Notifier) {
    let Some(h) = rt.tiles.handles.get(&id).cloned() else {
        return;
    };
    let name = state.display_name(&id);
    rt.handle.spawn(async move {
        n.send(crate::saved_folder::snapshot_done(
            snapshot(&h, &name, &dir).await,
        ));
    });
}

/// The window is back from the tray: every tile and the playback resume, and the GPU tidies up.
pub(super) fn resume_all(rt: &Runtime) {
    for h in rt.tiles.handles.values() {
        h.resume();
    }
    if let Some(pb) = &rt.tiles.playback {
        pb.handle.resume();
    }
    if let Some(gpu) = &rt.gpu {
        gpu.housekeeping();
    }
}
