//! Reducer tests: Playback day lists: fetching, caching and holding back while away.

use super::*;

fn open_day(st: &mut AppState, id: &DeviceId, day_start_unix: i64) -> Vec<Effect> {
    update(
        st,
        Msg::OpenPlayback {
            device: id.clone(),
            day: (2026, 11, 24),
            day_start_unix,
        },
    )
}

fn fetches(fx: &[Effect]) -> usize {
    fx.iter()
        .filter(|e| matches!(e, Effect::DayEventsFetch { .. }))
        .count()
}

#[test]
fn opening_playback_fetches_the_day_once_and_a_reply_fills_the_cache() {
    let id = DeviceId::lan("a");
    let mut st = state_with(&id);
    let day = 1_700_000_000;
    let fx = open_day(&mut st, &id, day);
    assert_eq!(fetches(&fx), 1);
    assert_eq!(
        st.day_events.load(&id, day),
        crate::day_events::Load::Loading
    );

    // Day change and back while the first fetch runs: no second request for that key.
    let fx = open_day(&mut st, &id, day);
    assert_eq!(fetches(&fx), 0, "one fetch per open, never a loop");

    update(
        &mut st,
        Msg::DayEventsLoaded {
            device: id.clone(),
            day_start_unix: day,
            day_end_unix: day + 86_400,
            fetched_unix: day + 100,
            events: Some(vec![(day + 50, EventKind::Person)]),
        },
    );
    assert_eq!(st.day_events.get(&id, day), [(day + 50, EventKind::Person)]);
}

#[test]
fn a_past_day_is_cached_and_not_fetched_again_but_a_new_day_is() {
    let id = DeviceId::lan("a");
    let mut st = state_with(&id);
    let day = 1_700_000_000; // long past: "now" is after it ended
    open_day(&mut st, &id, day);
    update(
        &mut st,
        Msg::DayEventsLoaded {
            device: id.clone(),
            day_start_unix: day,
            day_end_unix: day + 86_400,
            fetched_unix: unix_now(),
            events: Some(Vec::new()),
        },
    );
    assert_eq!(fetches(&open_day(&mut st, &id, day)), 0, "cached");
    let fx = update(
        &mut st,
        Msg::PlaybackSelectDay {
            day: (2026, 11, 23),
            day_start_unix: day - 86_400,
        },
    );
    assert_eq!(fetches(&fx), 1, "another day is another key");
}

#[test]
fn a_failed_fetch_leaves_the_history_alone_and_shows_nothing_to_the_user() {
    let id = DeviceId::lan("a");
    let mut st = state_with(&id);
    let day = 1_700_000_000;
    open_day(&mut st, &id, day);
    let banners = st.banners.len();
    let fx = update(
        &mut st,
        Msg::DayEventsLoaded {
            device: id.clone(),
            day_start_unix: day,
            day_end_unix: day + 86_400,
            fetched_unix: unix_now(),
            events: None,
        },
    );
    assert!(fx.is_empty());
    assert_eq!(st.banners.len(), banners, "no popup, no banner");
    assert!(st.day_events.get(&id, day).is_empty());
    assert_eq!(st.day_events.load(&id, day), crate::day_events::Load::Idle);
    // The next open tries again.
    assert_eq!(fetches(&open_day(&mut st, &id, day)), 1);
}

#[test]
fn eco_with_the_window_away_never_fetches_and_the_return_fetches_once() {
    let id = DeviceId::lan("a");
    let mut st = state_with(&id);
    st.settings.eco = true;
    update(&mut st, Msg::WindowAway(true));
    let day = 1_700_000_000;
    let fx = open_day(&mut st, &id, day);
    assert_eq!(fetches(&fx), 0, "away under Eco: nothing is fetched");
    assert_eq!(st.day_events.load(&id, day), crate::day_events::Load::Idle);

    // Still away: still nothing.
    assert!(update(&mut st, Msg::WindowAway(true)).is_empty());
    // Back: the held-back fetch goes out, exactly once.
    let fx = update(&mut st, Msg::WindowAway(false));
    assert_eq!(fetches(&fx), 1);
    assert!(update(&mut st, Msg::WindowAway(true)).is_empty());
    assert!(update(&mut st, Msg::WindowAway(false)).is_empty());
}

#[test]
fn without_eco_an_away_window_still_fetches() {
    let id = DeviceId::lan("a");
    let mut st = state_with(&id);
    st.settings.eco = false;
    update(&mut st, Msg::WindowAway(true));
    assert_eq!(fetches(&open_day(&mut st, &id, 1_700_000_000)), 1);
}

#[test]
fn closing_playback_drops_a_held_back_fetch() {
    let id = DeviceId::lan("a");
    let mut st = state_with(&id);
    st.settings.eco = true;
    update(&mut st, Msg::WindowAway(true));
    open_day(&mut st, &id, 1_700_000_000);
    update(&mut st, Msg::ClosePlayback);
    let fx = update(&mut st, Msg::WindowAway(false));
    assert_eq!(fetches(&fx), 0, "the panel is closed: nothing to fill");
}

#[test]
fn turning_eco_off_sends_the_held_back_fetch_right_away() {
    let id = DeviceId::lan("a");
    let mut st = state_with(&id);
    st.settings.eco = true;
    update(&mut st, Msg::WindowAway(true));
    open_day(&mut st, &id, 1_700_000_000);
    let fx = update(&mut st, Msg::SetEco(false));
    assert_eq!(
        fetches(&fx),
        1,
        "the gate is gone, the window need not return"
    );
    assert!(
        update(&mut st, Msg::WindowAway(false)).is_empty(),
        "and only once"
    );

    // Nothing parked: switching Eco off fetches nothing.
    let mut st = state_with(&id);
    st.settings.eco = true;
    open_day(&mut st, &id, 1_700_000_000);
    assert_eq!(fetches(&update(&mut st, Msg::SetEco(false))), 0);
}

#[test]
fn removing_a_camera_forgets_its_day_lists_and_a_parked_fetch() {
    let id = DeviceId::lan("a");
    let mut st = state_with(&id);
    let day = 1_700_000_000;
    open_day(&mut st, &id, day);
    update(
        &mut st,
        Msg::DayEventsLoaded {
            device: id.clone(),
            day_start_unix: day,
            day_end_unix: day + 86_400,
            fetched_unix: unix_now(),
            events: Some(vec![(day + 5, EventKind::Motion)]),
        },
    );
    assert!(!st.day_events.get(&id, day).is_empty());
    update(&mut st, Msg::RemoveCamera(id.clone()));
    assert!(st.day_events.get(&id, day).is_empty(), "no leak");
    assert_eq!(st.day_events.load(&id, day), crate::day_events::Load::Idle);

    // A late reply for the removed camera is not cached again.
    update(
        &mut st,
        Msg::DayEventsLoaded {
            device: id.clone(),
            day_start_unix: day,
            day_end_unix: day + 86_400,
            fetched_unix: unix_now(),
            events: Some(vec![(day + 5, EventKind::Motion)]),
        },
    );
    assert!(st.day_events.get(&id, day).is_empty());

    // A fetch parked by Eco does not outlive the playback the removal closed.
    let mut st = state_with(&id);
    st.settings.eco = true;
    update(&mut st, Msg::WindowAway(true));
    open_day(&mut st, &id, day);
    update(&mut st, Msg::RemoveCamera(id.clone()));
    assert!(!st.day_events.take_deferred());
}
