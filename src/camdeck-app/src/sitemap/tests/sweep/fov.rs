//! The field of view a scan measures: how it reaches the camera's analysis and the map, and what
//! it must not replace.

use camdeck_geo::{Estimate, Method, Source};

use super::*;

/// A finished scan of camera 0 whose stitch measured `hfov`.
fn measured(hfov: Option<f64>) -> ScanReport {
    let mut rep = report(0, 4, 0, false);
    rep.stitch.as_mut().expect("a stitch").hfov_deg = hfov;
    rep
}

/// Runs the build up to the solver, with `with` as the analysis of camera 0.
fn solve_effects(st: &mut AppState, with: CameraAnalysis) -> Vec<SitemapEffect> {
    let cam = key(0);
    let frames = Frames::Day;
    run(st, SitemapMsg::Grabbed { cam, frames });
    let cam = key(0);
    let analysis = Some(Box::new(with));
    run(st, SitemapMsg::Analysed { cam, analysis })
}

/// Scans camera 0, then runs the first build up to the solver.
fn scan_then_solve(hfov: Option<f64>, with: CameraAnalysis) -> (AppState, Vec<SitemapEffect>) {
    let mut st = approved(1);
    go(&mut st, SitemapMsg::SweepThenBuild(plans(1)));
    finish(&mut st, &measured(hfov));
    let fx = solve_effects(&mut st, with);
    (st, fx)
}

fn analysed_hfov(fx: &[SitemapEffect]) -> Estimate<f32> {
    match fx.first() {
        Some(SitemapEffect::Solve { analyses, .. }) => analyses[0].hfov_deg,
        other => panic!("expected a Solve effect, got {other:?}"),
    }
}

fn hfov_on(site: &SiteFile) -> Estimate<f32> {
    let pose = site.cameras.values().next().expect("a camera");
    pose.hfov_deg
}

#[test]
fn the_first_build_after_a_scan_uses_its_field_of_view() {
    let (mut st, fx) = scan_then_solve(Some(62.0), *analysis(0));
    let hfov = analysed_hfov(&fx);
    assert_eq!(hfov.value, 62.0);
    assert_eq!(hfov.label(), ConfidenceLabel::Fair);
    assert_eq!(hfov.source, Source::Auto(Method::SharedFeatures));

    run(&mut st, SitemapMsg::Solved(Box::new(site_from(&fx))));
    let site = st.sitemap.site.as_ref().expect("a map");
    assert_eq!(hfov_on(site), hfov);
}

#[test]
fn a_scan_without_a_usable_field_of_view_leaves_the_default() {
    for hfov in [None, Some(f64::NAN), Some(0.0), Some(179.0)] {
        let (_, fx) = scan_then_solve(hfov, *analysis(0));
        assert_eq!(analysed_hfov(&fx), analysis(0).hfov_deg, "{hfov:?}");
    }
}

#[test]
fn a_failed_scan_teaches_no_field_of_view() {
    let mut st = approved(1);
    go(&mut st, SitemapMsg::SweepThenBuild(plans(1)));
    let mut rep = measured(Some(62.0));
    rep.outcome = Outcome::Failed;
    finish(&mut st, &rep);
    let fx = solve_effects(&mut st, *analysis(0));
    assert_eq!(analysed_hfov(&fx), analysis(0).hfov_deg);
}

#[test]
fn a_better_source_keeps_its_field_of_view() {
    for source in [Source::Auto(Method::VanishingPoint), Source::OwnerSet] {
        let mut better = *analysis(0);
        better.hfov_deg = Estimate {
            value: 80.0,
            cov: 4.0,
            source,
        };
        let (_, fx) = scan_then_solve(Some(62.0), better.clone());
        assert_eq!(analysed_hfov(&fx), better.hfov_deg);
        assert_eq!(hfov_on(&site_from(&fx)), better.hfov_deg);
    }
}

#[test]
fn the_field_of_view_is_still_used_after_a_restart_and_a_rebuild() {
    let (mut st, fx) = scan_then_solve(Some(62.0), *analysis(0));
    run(&mut st, SitemapMsg::Solved(Box::new(site_from(&fx))));
    let site = st.sitemap.site.expect("a map");
    let opened = SiteFile::from_bytes(&site.to_bytes().expect("encodes")).expect("opens");

    let mut fresh = state_with(1);
    run(&mut fresh, SitemapMsg::Loaded(Some(Box::new(opened))));
    let again = solved_site(&mut fresh, 1);
    assert_eq!(hfov_on(&again).value, 62.0);
    assert_eq!(again.reach, site.reach);
}

#[test]
fn a_scan_does_not_replace_the_field_of_view_and_reach_the_owner_set() {
    let mut st = approved(1);
    let site = solved_site(&mut st, 1);
    run(&mut st, SitemapMsg::Solved(Box::new(site)));
    let view = known_view(&st, 0);
    for edit in [OwnerEdit::CameraHfov(90.0), OwnerEdit::CameraReach(14.0)] {
        run(&mut st, SitemapMsg::Edit(view.clone(), edit));
    }

    go(&mut st, SitemapMsg::SweepThenBuild(plans(1)));
    finish(&mut st, &measured(Some(62.0)));
    let fx = solve_effects(&mut st, *analysis(0));
    assert_eq!(analysed_hfov(&fx).value, 62.0, "the scan measured another");
    run(&mut st, SitemapMsg::Solved(Box::new(site_from(&fx))));

    let site = st.sitemap.site.as_ref().expect("a map");
    assert_eq!(hfov_on(site).value, 90.0);
    assert_eq!(hfov_on(site).source, Source::OwnerSet);
    assert_eq!(reach_m(&site.cameras[&view]), 14.0);
}
