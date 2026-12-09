//! "Try again in daylight": the wait, its cancel and the build it starts.

use super::*;

fn grabs(fx: &[SitemapEffect]) -> usize {
    fx.iter()
        .filter(|e| matches!(e, SitemapEffect::GrabStills { .. }))
        .count()
}

#[test]
fn asking_for_daylight_waits_for_the_morning() {
    let mut st = state_with(2);
    let fx = run(&mut st, SitemapMsg::RetryInDaylight);
    assert_eq!(fx, vec![SitemapEffect::WakeInDaylight { ticket: 1 }]);
    assert!(st.sitemap.retry.waiting);
}

#[test]
fn the_morning_builds_again_for_every_camera() {
    let mut st = state_with(2);
    run(&mut st, SitemapMsg::RetryInDaylight);
    let fx = run(&mut st, SitemapMsg::DaylightDue(1));
    assert_eq!(grabs(&fx), 2);
    assert!(!st.sitemap.retry.waiting);
}

#[test]
fn a_cancelled_wait_builds_nothing() {
    let mut st = state_with(2);
    run(&mut st, SitemapMsg::RetryInDaylight);
    run(&mut st, SitemapMsg::CancelRetry);
    assert!(!st.sitemap.retry.waiting);
    assert!(run(&mut st, SitemapMsg::DaylightDue(1)).is_empty());
}

#[test]
fn only_the_newest_wait_builds() {
    let mut st = state_with(1);
    run(&mut st, SitemapMsg::RetryInDaylight);
    run(&mut st, SitemapMsg::CancelRetry);
    run(&mut st, SitemapMsg::RetryInDaylight);
    assert!(run(&mut st, SitemapMsg::DaylightDue(1)).is_empty());
    assert!(st.sitemap.retry.waiting);
    assert_eq!(grabs(&run(&mut st, SitemapMsg::DaylightDue(2))), 1);
}

#[test]
fn building_by_hand_ends_the_wait() {
    let mut st = state_with(1);
    run(&mut st, SitemapMsg::RetryInDaylight);
    run(&mut st, SitemapMsg::StartBuild);
    assert!(!st.sitemap.retry.waiting);
}

#[test]
fn a_busy_morning_waits_for_the_next_one() {
    let mut st = state_with(1);
    run(&mut st, SitemapMsg::StartBuild);
    let ticket = st.sitemap.retry.arm();
    let fx = run(&mut st, SitemapMsg::DaylightDue(ticket));
    assert_eq!(
        fx,
        vec![SitemapEffect::WakeInDaylight { ticket: ticket + 1 }]
    );
    assert!(st.sitemap.retry.waiting);
    assert_eq!(*st.sitemap.build.state(), BuildState::Capturing);
}

#[test]
fn asking_twice_keeps_one_wait() {
    let mut st = state_with(1);
    run(&mut st, SitemapMsg::RetryInDaylight);
    assert!(run(&mut st, SitemapMsg::RetryInDaylight).is_empty());
    assert_eq!(st.sitemap.retry.ticket, 1);
}

#[test]
fn a_lost_wait_ends_only_itself() {
    let mut st = state_with(1);
    run(&mut st, SitemapMsg::RetryInDaylight);
    run(&mut st, SitemapMsg::CancelRetry);
    run(&mut st, SitemapMsg::RetryInDaylight);
    run(&mut st, SitemapMsg::RetryLost(1));
    assert!(st.sitemap.retry.waiting);
    run(&mut st, SitemapMsg::RetryLost(2));
    assert!(!st.sitemap.retry.waiting);
}

#[test]
fn a_read_only_map_never_waits() {
    let mut st = state_with(1);
    st.sitemap.read_only = true;
    assert!(run(&mut st, SitemapMsg::RetryInDaylight).is_empty());
    assert!(!st.sitemap.retry.waiting);
}
