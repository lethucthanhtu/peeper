//! Undo of a heading set by hand: the estimate from before comes back as it was, and an Undo that
//! came too late changes nothing.

use camdeck_geo::{Estimate, Method, Source};
use camdeck_sitemap::pose::CameraPose;

use super::*;

/// A guess of the app, with an uncertainty of its own.
fn guess() -> Estimate<f32> {
    Estimate {
        value: 33.0,
        cov: 144.0,
        source: Source::Auto(Method::SharedFeatures),
    }
}

/// A map of two cameras; the app guessed the heading of the first.
fn mapped() -> (AppState, ViewKey) {
    let mut st = state_with(2);
    let site = solved_site(&mut st, 2);
    run(&mut st, SitemapMsg::Solved(Box::new(site)));
    let view = known_view(&st, 0);
    site_mut(&mut st)
        .cameras
        .get_mut(&view)
        .expect("a pose")
        .yaw_deg = guess();
    (st, view)
}

fn site_mut(st: &mut AppState) -> &mut SiteFile {
    st.sitemap.site.as_mut().expect("a map")
}

fn pose(st: &AppState, view: &ViewKey) -> CameraPose {
    st.sitemap.site.as_ref().expect("a map").cameras[view].clone()
}

fn yaw(st: &mut AppState, view: &ViewKey, deg: f32) -> Vec<SitemapEffect> {
    let edit = OwnerEdit::CameraYaw(deg);
    run(st, SitemapMsg::Edit(view.clone(), edit))
}

/// Sets the heading to `deg` and gives what undoes it.
fn set(st: &mut AppState, view: &ViewKey, deg: f32) -> HeadingUndo {
    let was = pose(st, view).yaw_deg;
    yaw(st, view, deg);
    HeadingUndo {
        view: view.clone(),
        set: pose(st, view).yaw_deg.value,
        was,
        built_at: site_mut(st).built_at,
    }
}

/// The whole map, without what every redraw numbers afresh.
fn drawn(site: &SiteFile) -> SiteFile {
    let mut site = site.clone();
    crate::sitemap::regrid(&mut site);
    for (n, spot) in site.blind_spots.iter_mut().enumerate() {
        spot.key = n as u32;
    }
    site
}

fn now(st: &AppState) -> SiteFile {
    drawn(st.sitemap.site.as_ref().expect("a map"))
}

/// The map that `fx` writes to the disk.
fn saved(fx: &[SitemapEffect]) -> SiteFile {
    match fx {
        [SitemapEffect::Save(site)] => (**site).clone(),
        other => panic!("not one save: {other:?}"),
    }
}

fn undo(st: &mut AppState, undo: HeadingUndo) -> Vec<SitemapEffect> {
    run(st, SitemapMsg::UndoHeading(undo))
}

/// The Undo is too late: it saves nothing and the map stays as it is.
fn does_nothing(st: &mut AppState, late: HeadingUndo) {
    let before = st.sitemap.site.clone();
    assert_eq!(undo(st, late), []);
    assert_eq!(st.sitemap.site, before);
}

#[test]
fn the_estimate_from_before_comes_back_with_its_source() {
    let (mut st, view) = mapped();
    let before = now(&st);
    let done = set(&mut st, &view, 200.0);
    assert_eq!(pose(&st, &view).yaw_deg.source, Source::OwnerSet);
    let fx = undo(&mut st, done);
    assert_eq!(pose(&st, &view).yaw_deg, guess());
    assert_eq!(now(&st), before, "the whole map, with no edit left");
    assert_eq!(drawn(&saved(&fx)), before, "and it is saved");
    match &st.sitemap.poses[&view] {
        PoseState::Known { pose, .. } => assert_eq!(pose.yaw_deg, guess()),
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_owner_s_earlier_heading_comes_back_as_the_owner_s() {
    let (mut st, view) = mapped();
    yaw(&mut st, &view, 100.0);
    let before = now(&st);
    let done = set(&mut st, &view, 170.0);
    undo(&mut st, done);
    assert_eq!(now(&st), before);
    assert_eq!(pose(&st, &view).yaw_deg.source, Source::OwnerSet);
}

#[test]
fn the_other_edits_of_the_camera_stay() {
    let (mut st, view) = mapped();
    for edit in [
        OwnerEdit::CameraHeight(3.5),
        OwnerEdit::CameraPosition([4.0, 5.0]),
    ] {
        run(&mut st, SitemapMsg::Edit(view.clone(), edit));
    }
    let before = now(&st);
    let done = set(&mut st, &view, 170.0);
    undo(&mut st, done);
    assert_eq!(now(&st), before);
    assert_eq!(site_mut(&mut st).edits[&view].len(), 2);
}

#[test]
fn an_undone_heading_does_not_return_after_a_restart_or_a_new_build() {
    let (mut st, view) = mapped();
    let done = set(&mut st, &view, 170.0);
    let file = saved(&undo(&mut st, done));

    let mut next = state_with(2);
    let opened = Opened {
        file,
        read_only: false,
    };
    run(&mut next, SitemapMsg::Loaded(Some(Box::new(opened))));
    assert_eq!(pose(&next, &view).yaw_deg, guess());

    let rebuilt = solved_site(&mut next, 2);
    run(&mut next, SitemapMsg::Solved(Box::new(rebuilt)));
    assert_ne!(pose(&next, &view).yaw_deg.source, Source::OwnerSet);
}

#[test]
fn an_undo_after_a_new_build_does_nothing() {
    let (mut st, view) = mapped();
    let late = set(&mut st, &view, 170.0);
    let mut rebuilt = solved_site(&mut st, 2);
    rebuilt.built_at += 60;
    run(&mut st, SitemapMsg::Solved(Box::new(rebuilt)));
    assert_eq!(pose(&st, &view).yaw_deg.source, Source::OwnerSet, "kept");
    does_nothing(&mut st, late);
}

#[test]
fn an_undo_after_the_camera_was_marked_moved_does_nothing() {
    let (mut st, view) = mapped();
    let late = set(&mut st, &view, 170.0);
    site_mut(&mut st).forget_heading(&view.camera);
    does_nothing(&mut st, late);
}

#[test]
fn an_undo_after_a_second_change_does_nothing() {
    let (mut st, view) = mapped();
    let late = set(&mut st, &view, 170.0);
    yaw(&mut st, &view, 20.0);
    does_nothing(&mut st, late);
}

#[test]
fn an_undo_does_nothing_when_the_map_no_longer_shows_the_heading_as_the_owner_s() {
    let (mut st, view) = mapped();
    let late = set(&mut st, &view, 170.0);
    // The edit is still in the file, only what the map shows is different.
    let shown = pose(&st, &view).yaw_deg;
    let other_source = Estimate {
        source: guess().source,
        ..shown
    };
    let other_value = Estimate {
        value: 20.0,
        ..shown
    };
    for yaw_deg in [other_source, other_value] {
        let cameras = &mut site_mut(&mut st).cameras;
        cameras.get_mut(&view).expect("a pose").yaw_deg = yaw_deg;
        does_nothing(&mut st, late.clone());
    }
}

#[test]
fn an_undo_does_nothing_when_the_file_holds_another_heading_of_the_owner() {
    let (mut st, view) = mapped();
    let late = set(&mut st, &view, 170.0);
    // The map still shows the heading, only the recorded edit is different.
    site_mut(&mut st)
        .edits
        .insert(view, vec![OwnerEdit::CameraYaw(20.0)]);
    does_nothing(&mut st, late);
}

#[test]
fn an_undo_that_cannot_be_right_does_nothing() {
    let (mut st, view) = mapped();
    let done = set(&mut st, &view, 170.0);

    let mut unknown = done.clone();
    unknown.view.camera = key(9);
    does_nothing(&mut st, unknown);

    for (value, cov) in [(f32::NAN, 1.0), (f32::INFINITY, 1.0), (10.0, f32::NAN)] {
        let mut broken = done.clone();
        broken.was.value = value;
        broken.was.cov = cov;
        does_nothing(&mut st, broken);
    }

    st.sitemap.read_only = true;
    does_nothing(&mut st, done);
}

#[test]
fn setting_a_heading_and_undoing_it_send_nothing_to_a_camera() {
    let (mut st, view) = mapped();
    let edit = SitemapMsg::Edit(view.clone(), OwnerEdit::CameraYaw(170.0));
    let done = set(&mut st, &view, 170.0);
    for m in [edit, SitemapMsg::UndoHeading(done)] {
        let fx = crate::state::update(&mut st, Msg::Sitemap(m));
        assert!(
            matches!(&fx[..], [Effect::Sitemap(SitemapEffect::Save(_))]),
            "{fx:?}"
        );
    }
}
