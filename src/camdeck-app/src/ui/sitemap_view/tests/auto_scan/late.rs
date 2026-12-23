//! A camera that becomes ready while the Map is open is scanned during that visit.

use super::*;

#[test]
fn a_camera_that_becomes_ready_while_the_map_is_open_is_scanned_in_that_visit() {
    for st in [state_with(2), state_with_map(2)] {
        let mut st = open(st);
        let none = SitemapMsg::ScansLoaded(ScanRecords::default());
        update(&mut st, Msg::Sitemap(none));
        let mut rig = Rig::new(st, Tiles::default());
        // A first build may run: no scan starts beside it.
        rig.state.borrow_mut().sitemap.build = Default::default();
        rig.harness.run();
        assert!(!rig.state.borrow().sitemap.sweep.is_active());

        make_scannable(&mut rig.state.borrow_mut(), &dev(0));
        rig.harness.run();
        rig.records_are_on_disk();
        assert!(rig.state.borrow().scan.is_scanning(&dev(0)));
    }
}
