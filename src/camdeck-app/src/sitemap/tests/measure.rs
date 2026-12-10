//! The turning-range measurement in the app state (ADR-0074): its start checks, takeover, quit and
//! the range kept on the map. No camera is involved; the runner's effects are only inspected.

use camdeck_sitemap::model::{PanRange, RangeSource};

use super::*;
use crate::pan_measure::{Failure, Phase};
use crate::state::pan_measure::{Ending, MeasureEffect, MeasureMsg, Outcome, Refusal};

/// One camera on a freshly built map.
fn built() -> AppState {
    let mut st = state_with(1);
    let site = solved_site(&mut st, 1);
    run(&mut st, SitemapMsg::Solved(Box::new(site)));
    run(&mut st, SitemapMsg::Answer(Answer::Skip));
    st
}

fn send(st: &mut AppState, m: MeasureMsg) -> Vec<Effect> {
    crate::state::update(st, Msg::PanMeasure(m))
}

/// Starts measuring camera 0 and returns the measurement number.
fn started(st: &mut AppState) -> u64 {
    let fx = send(st, MeasureMsg::Start(dev(0)));
    match fx.as_slice() {
        [Effect::PanMeasure(MeasureEffect::Start { seq, device, .. })] if device == &dev(0) => *seq,
        other => panic!("expected a start, got {other:?}"),
    }
}

fn refusal(st: &AppState) -> Option<Refusal> {
    match st.pan_measure.last {
        Some(Outcome::Refused(r)) => Some(r),
        _ => None,
    }
}

fn cancels(fx: &[Effect]) -> Vec<Ending> {
    fx.iter()
        .filter_map(|e| match e {
            Effect::PanMeasure(MeasureEffect::Cancel { ending, .. }) => Some(*ending),
            _ => None,
        })
        .collect()
}

fn range() -> PanRange {
    PanRange {
        left_limit: Some(-1.0),
        right_limit: Some(1.0),
        span_deg: Some(340.0),
        left_deg: Some(170.0),
        full_turn: false,
        source: RangeSource::Pictures,
    }
}

#[test]
fn a_camera_on_the_map_starts_with_its_field_of_view_and_home() {
    let mut st = built();
    st.active_preset.insert(dev(0), PresetId::new("1"));
    let fx = send(&mut st, MeasureMsg::Start(dev(0)));
    let Some(Effect::PanMeasure(MeasureEffect::Start { request, .. })) = fx.first() else {
        panic!("expected a start, got {fx:?}");
    };
    assert_eq!(request.home, Some(PresetId::new("1")));
    assert!(request.hfov_deg.is_some_and(|h| h > 0.0));
    assert!(st.pan_measure.is_measuring(&dev(0)));
}

#[test]
fn the_start_checks_refuse_with_a_reason() {
    let mut st = state_with(1);
    send(&mut st, MeasureMsg::Start(dev(0)));
    assert_eq!(refusal(&st), Some(Refusal::NotOnMap));

    let mut st = built();
    st.recordings.insert(dev(0), Instant::now());
    let fx = send(&mut st, MeasureMsg::Start(dev(0)));
    assert!(fx.is_empty());
    assert_eq!(refusal(&st), Some(Refusal::Recording));

    let mut st = built();
    st.sitemap.read_only = true;
    send(&mut st, MeasureMsg::Start(dev(0)));
    assert_eq!(refusal(&st), Some(Refusal::Unavailable));

    let mut st = built();
    started(&mut st);
    let fx = send(&mut st, MeasureMsg::Start(dev(0)));
    assert!(fx.is_empty(), "one camera at a time");
    assert_eq!(refusal(&st), Some(Refusal::Busy));
}

#[test]
fn a_finished_measurement_is_kept_on_the_map_and_saved() {
    let mut st = built();
    let seq = started(&mut st);
    let fx = send(
        &mut st,
        MeasureMsg::Done {
            seq,
            result: Ok(range()),
        },
    );
    assert!(
        matches!(fx.as_slice(), [Effect::Sitemap(SitemapEffect::Save(_))]),
        "{fx:?}"
    );
    let site = st.sitemap.site.as_ref().expect("a map");
    assert_eq!(site.ranges.get(&key(0)), Some(&range()));
    assert!((site.deg_per_unit(&key(0)) - 170.0).abs() < 0.01);
    assert!(st.pan_measure.running.is_none());
}

#[test]
fn a_reply_of_an_earlier_measurement_is_dropped() {
    let mut st = built();
    let seq = started(&mut st);
    send(
        &mut st,
        MeasureMsg::Done {
            seq: seq + 7,
            result: Ok(range()),
        },
    );
    assert!(st.pan_measure.is_measuring(&dev(0)));
    send(
        &mut st,
        MeasureMsg::Progress {
            seq,
            phase: Phase::Right,
        },
    );
    let phase = st.pan_measure.running.as_ref().and_then(|r| r.phase);
    assert_eq!(phase, Some(Phase::Right));
}

#[test]
fn cancel_brings_the_camera_back_before_the_measurement_closes() {
    let mut st = built();
    let seq = started(&mut st);
    let fx = send(&mut st, MeasureMsg::Cancel);
    assert_eq!(cancels(&fx), [Ending::Return]);
    assert!(st.pan_measure.is_measuring(&dev(0)), "still coming back");
    send(
        &mut st,
        MeasureMsg::Done {
            seq,
            result: Err(Failure::Cancelled),
        },
    );
    assert!(st.pan_measure.running.is_none());
    assert!(
        st.sitemap
            .site
            .as_ref()
            .is_some_and(|s| s.ranges.is_empty())
    );
}

#[test]
fn another_move_of_the_camera_takes_it_over() {
    let mut st = built();
    started(&mut st);
    let v = PtzVelocity {
        pan: 0.5,
        tilt: 0.0,
        zoom: 0.0,
    };
    let fx = crate::state::update(&mut st, Msg::Ptz(dev(0), PtzCmd::Move(v)));
    assert_eq!(cancels(&fx), [Ending::TakeOver]);
    let cancel_at = fx
        .iter()
        .position(|e| matches!(e, Effect::PanMeasure(_)))
        .expect("a cancel");
    let move_at = fx
        .iter()
        .position(|e| matches!(e, Effect::Ptz(..)))
        .expect("the move");
    assert!(cancel_at < move_at, "the runner stops before the new move");
    assert!(st.pan_measure.running.is_none());
    assert_eq!(
        st.pan_measure.last,
        Some(Outcome::Failed {
            device: dev(0),
            failure: Failure::TakenOver,
        }),
        "the panel says the camera was stopped, not sent back"
    );
}

#[test]
fn quitting_the_app_stops_the_measurement() {
    let mut st = built();
    started(&mut st);
    let fx = crate::state::update(&mut st, Msg::Scan(crate::state::scan::ScanEvent::Shutdown));
    assert_eq!(cancels(&fx), [Ending::Quit]);
    assert!(st.pan_measure.running.is_none());
}

#[test]
fn removing_the_camera_ends_its_measurement() {
    let mut st = built();
    started(&mut st);
    let fx = crate::state::update(&mut st, Msg::RemoveCamera(dev(0)));
    assert_eq!(cancels(&fx), [Ending::Removed]);
    assert!(st.pan_measure.running.is_none());
}

/// ADR-0074 accepts it: a recording that starts mid-measure shows the sweep, and the measure goes
/// on. Only a recording already running keeps a measure from starting.
#[test]
fn a_recording_that_starts_mid_measure_lets_it_finish() {
    let mut st = built();
    let seq = started(&mut st);
    let fx = crate::state::update(
        &mut st,
        Msg::Recording(
            dev(0),
            crate::state::RecordEvent::Started(std::time::Instant::now()),
        ),
    );
    assert!(cancels(&fx).is_empty(), "{fx:?}");
    assert!(st.pan_measure.is_measuring(&dev(0)));
    send(
        &mut st,
        MeasureMsg::Done {
            seq,
            result: Ok(range()),
        },
    );
    assert!(matches!(
        st.pan_measure.last,
        Some(Outcome::Measured { .. })
    ));
}
