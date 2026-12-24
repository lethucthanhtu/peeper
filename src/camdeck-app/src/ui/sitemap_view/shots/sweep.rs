//! The Map screen while a camera that can turn is scanned (ADR-0078 section 4): the sweep runs
//! through the app's own messages, on a demo camera that no command can reach.

use camdeck_core::caps::PtzCaps;
use camdeck_core::ids::{DeviceId, PresetId};

use crate::sitemap::SitemapMsg;
use crate::state::scan::{ConfigMode, ScanConfig, ScanEvent, make_scannable, plan};
use crate::state::{AppState, Msg, update};

/// Starts the sweep of `camera`, from its first saved position to its second.
pub(in crate::ui::sitemap_view) fn start(state: &mut AppState, camera: DeviceId) {
    make_scannable(state, &camera);
    let caps = PtzCaps {
        continuous: true,
        presets: true,
        ..PtzCaps::default()
    };
    let [home, stop] = ["1", "2"].map(PresetId::new);
    let cfg = ScanConfig {
        presets: vec![home.clone(), stop.clone()],
        home,
        mode: ConfigMode::Presets { stops: vec![stop] },
        hfov_prior_deg: 60.0,
    };
    let cameras = vec![(camera, plan(&caps, &cfg).expect("a plan"))];
    update(state, Msg::Scan(ScanEvent::Approve));
    update(state, Msg::Sitemap(SitemapMsg::SweepThenBuild(cameras)));
    assert!(state.sitemap.sweep.is_active(), "the sweep did not start");
}
