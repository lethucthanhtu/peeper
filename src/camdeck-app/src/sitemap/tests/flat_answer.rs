//! The owner's inside/outside answer on a 2D map, which starts without a spatial section: it is
//! saved, survives a restart and a rebuild, and changes nothing about the other cameras.

use camdeck_sitemap::model::Mount;

use super::*;

/// `n` cameras on a 2D map.
fn flat(n: u8) -> AppState {
    let mut st = state_with(n);
    let site = solved_site(&mut st, n);
    run(&mut st, SitemapMsg::Solved(Box::new(site)));
    assert_eq!(shown(&st).spatial, None);
    st
}

fn shown(st: &AppState) -> &SiteFile {
    st.sitemap.site.as_ref().expect("a map")
}

fn answer(st: &mut AppState, n: u8, mount: Mount) -> Vec<SitemapEffect> {
    let camera = key(n);
    run(st, SitemapMsg::SetMountFact { camera, mount })
}

/// The one site `fx` saves, written out and opened again.
fn reopened(fx: &[SitemapEffect]) -> SiteFile {
    let [SitemapEffect::Save(site)] = fx else {
        panic!("expected one Save effect, got {fx:?}");
    };
    let bytes = site.to_bytes().expect("bytes");
    SiteFile::from_bytes(&bytes).expect("a site file").file
}

/// The owner's answer for camera `n` in `site`.
fn fact(site: &SiteFile, n: u8) -> Option<&Mount> {
    site.spatial.as_ref()?.mount_facts.get(&key(n))
}

/// The next build of `old`, where every camera saw open sky: a sign of being outdoors.
fn rebuilt_under_open_sky(old: &SiteFile, n: u8) -> SiteFile {
    let cams: Vec<CameraKey> = (0..n).map(key).collect();
    let analyses: Vec<CameraAnalysis> = cams
        .iter()
        .map(|cam| {
            let mut a = CameraAnalysis::unmeasured(cam.clone());
            a.size = (640, 360);
            a.sky = Some(0.5);
            a
        })
        .collect();
    build_all(&cams, &analyses, Some(old), 2, false).expect("a site")
}

#[test]
fn an_answer_is_saved_and_there_after_a_restart() {
    let mut st = flat(2);
    let saved = reopened(&answer(&mut st, 0, Mount::Indoor));
    assert_eq!(fact(&saved, 0), Some(&Mount::Indoor));
    assert_eq!(&saved, shown(&st));
}

#[test]
fn an_answer_survives_a_rebuild_and_adds_no_guess_for_the_others() {
    let mut st = flat(2);
    answer(&mut st, 0, Mount::Indoor);
    let next = rebuilt_under_open_sky(shown(&st), 2);
    assert_eq!(fact(&next, 0), Some(&Mount::Indoor));
    let spatial = next.spatial.as_ref().expect("the answer's section");
    assert!(spatial.mounts.is_empty(), "{:?}", spatial.mounts);
}

#[test]
fn taking_the_only_answer_back_saves_a_plain_2d_map() {
    let mut st = flat(2);
    answer(&mut st, 0, Mount::Indoor);
    let saved = reopened(&answer(&mut st, 0, Mount::Unknown));
    assert_eq!(saved.spatial, None);
    assert_eq!(rebuilt_under_open_sky(&saved, 2).spatial, None);
}

#[test]
fn taking_one_answer_back_keeps_the_other() {
    let mut st = flat(2);
    answer(&mut st, 0, Mount::Indoor);
    answer(&mut st, 1, Mount::Outdoor);
    let saved = reopened(&answer(&mut st, 0, Mount::Unknown));
    assert_eq!(fact(&saved, 0), None);
    assert_eq!(fact(&saved, 1), Some(&Mount::Outdoor));
}

#[test]
fn an_answer_that_changes_nothing_writes_nothing() {
    let mut st = flat(2);
    assert_eq!(answer(&mut st, 0, Mount::Unknown), []);
    assert_eq!(answer(&mut st, 9, Mount::Indoor), [], "not on the map");
    assert_eq!(shown(&st).spatial, None);

    assert_eq!(answer(&mut st, 0, Mount::Indoor).len(), 1);
    assert_eq!(answer(&mut st, 0, Mount::Indoor), [], "the same again");
}
