//! What the Map screen says while a camera turns by itself, and that a refusal stays out of the
//! scan dialog.

use super::*;
use crate::i18n::map::map2d;
use crate::i18n::scan as words;
use crate::state::scan::StartError;
use egui::accesskit::Role;

fn cloud() -> Tiles {
    Tiles {
        cloud: true,
        ..Tiles::default()
    }
}

#[test]
fn the_progress_names_the_camera_and_stop_ends_it_with_and_without_a_map() {
    for st in [state_with(2), state_with_map(2)] {
        let mut rig = Rig::new(due(st), Tiles::default());
        rig.records_are_on_disk();
        assert!(rig.has(words::sweep_title()));
        assert!(rig.has("Sweeping Gate, camera 1 of 1..."));
        assert!(!rig.has(words::sweep_alerts()), "a camera on the network");
        rig.harness
            .get_by_role_and_label(Role::Button, map2d::scan_stop())
            .click();
        rig.harness.run();
        assert_eq!(rig.cancels(), 1);
    }
}

#[test]
fn a_camera_reached_through_a_cloud_warns_of_motion_alerts() {
    for st in [state_with(2), state_with_map(2)] {
        let mut rig = Rig::new(due(st), cloud());
        rig.records_are_on_disk();
        assert!(rig.has("Sweeping Gate, camera 1 of 1..."));
        assert!(rig.has(words::sweep_alerts()));
    }
}

/// `scan.rejected` belongs to the scan dialog, so the dialog of Yard never shows why the map
/// could not scan Gate.
#[test]
fn a_refused_camera_leaves_the_dialog_of_another_camera_alone() {
    for before in [None, Some(StartError::Busy)] {
        let mut st = due(state_with_map(2));
        st.scan.rejected = before;
        let mut rig = Rig::new(st, Tiles::default());
        // Eco comes on while the record is being written: the pass has begun.
        rig.state.borrow_mut().settings.eco = true;
        rig.records_are_on_disk();
        let st = rig.state.borrow();
        assert!(st.sitemap.sweep.note().is_some(), "the scan was refused");
        assert_eq!(st.scan.rejected, before);
    }
}
