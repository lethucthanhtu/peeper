//! Reducer tests: Playback: open, play, pause, autoplay of an alarm, snapshot and clip export.

use super::*;

#[test]
fn playback_open_load_play_and_close() {
    let id = DeviceId::lan("a");
    let mut st = state_with(&id);

    // Unknown camera is ignored.
    assert!(
        update(
            &mut st,
            Msg::OpenPlayback {
                device: DeviceId::lan("missing"),
                day: (2026, 11, 24),
                day_start_unix: 1_700_000_000,
            }
        )
        .is_empty()
    );
    assert!(st.playback.is_none());

    // Open starts loading and requests list for 24h window.
    let fx = update(
        &mut st,
        Msg::OpenPlayback {
            device: id.clone(),
            day: (2026, 11, 24),
            day_start_unix: 1_700_000_000,
        },
    );
    assert!(matches!(
        fx.as_slice(),
        [
            Effect::PlaybackStop,
            Effect::PlaybackList {
                device,
                from_unix: 1_700_000_000,
                to_unix: 1_700_086_400,
                request_id: 1
            },
            Effect::DayEventsFetch {
                day_start_unix: 1_700_000_000,
                ..
            }
        ] if device == &id
    ));
    assert_eq!(
        st.playback.as_ref().unwrap().status,
        PlaybackStatus::Loading
    );

    // Stale reply is ignored.
    update(
        &mut st,
        Msg::PlaybackSegmentsLoaded {
            request_id: 99,
            result: Ok(vec![(1_700_001_000, 1_700_002_000)]),
        },
    );
    assert_eq!(
        st.playback.as_ref().unwrap().status,
        PlaybackStatus::Loading
    );

    // Matching reply sorts segments and marks Ready.
    update(
        &mut st,
        Msg::PlaybackSegmentsLoaded {
            request_id: 1,
            result: Ok(vec![
                (1_700_003_000, 1_700_004_000),
                (1_700_001_000, 1_700_002_000),
            ]),
        },
    );
    let pb = st.playback.as_ref().unwrap();
    assert_eq!(pb.status, PlaybackStatus::Ready);
    assert_eq!(
        pb.segments,
        vec![
            (1_700_001_000, 1_700_002_000),
            (1_700_003_000, 1_700_004_000)
        ]
    );

    // Invalid range is ignored.
    assert!(
        update(
            &mut st,
            Msg::PlaybackPlay {
                from_unix: 100,
                to_unix: 100
            }
        )
        .is_empty()
    );

    // Valid range opens playback.
    let fx = update(
        &mut st,
        Msg::PlaybackPlay {
            from_unix: 1_700_001_000,
            to_unix: 1_700_002_000,
        },
    );
    assert!(matches!(
        fx.as_slice(),
        [Effect::PlaybackOpen {
            device,
            from_unix: 1_700_001_000,
            to_unix: 1_700_002_000
        }] if device == &id
    ));
    assert_eq!(
        st.playback.as_ref().unwrap().playing,
        Some((1_700_001_000, 1_700_002_000))
    );

    // Retry while playing retries the stream.
    let fx = update(&mut st, Msg::PlaybackRetry);
    assert!(matches!(fx.as_slice(), [Effect::PlaybackRetry]));

    // Selecting another day stops playback and bumps request_id.
    let fx = update(
        &mut st,
        Msg::PlaybackSelectDay {
            day: (2026, 11, 23),
            day_start_unix: 1_699_913_600,
        },
    );
    assert!(matches!(
        fx.as_slice(),
        [
            Effect::PlaybackStop,
            Effect::PlaybackList {
                request_id: 2,
                from_unix: 1_699_913_600,
                to_unix: 1_700_000_000,
                ..
            },
            Effect::DayEventsFetch {
                day_start_unix: 1_699_913_600,
                ..
            }
        ]
    ));
    assert!(st.playback.as_ref().unwrap().playing.is_none());
    assert!(st.playback.as_ref().unwrap().segments.is_empty());

    // List failure then retry re-lists.
    update(
        &mut st,
        Msg::PlaybackSegmentsLoaded {
            request_id: 2,
            result: Err(PlaybackListError::Message("boom".into())),
        },
    );
    assert_eq!(
        st.playback.as_ref().unwrap().status,
        PlaybackStatus::Failed("boom".into())
    );
    let fx = update(&mut st, Msg::PlaybackRetry);
    assert!(matches!(
        fx.as_slice(),
        [Effect::PlaybackList { request_id: 3, .. }]
    ));

    // Unsupported reply.
    update(
        &mut st,
        Msg::PlaybackSegmentsLoaded {
            request_id: 3,
            result: Err(PlaybackListError::Unsupported),
        },
    );
    assert_eq!(
        st.playback.as_ref().unwrap().status,
        PlaybackStatus::Unsupported
    );

    // Close stops playback once.
    let fx = update(&mut st, Msg::ClosePlayback);
    assert!(matches!(fx.as_slice(), [Effect::PlaybackStop]));
    assert!(st.playback.is_none());
    assert!(update(&mut st, Msg::ClosePlayback).is_empty());
}

fn open_playback_on(st: &mut AppState, id: &DeviceId) {
    update(
        st,
        Msg::OpenPlayback {
            device: id.clone(),
            day: (2026, 11, 24),
            day_start_unix: 1_700_000_000,
        },
    );
    update(
        st,
        Msg::PlaybackSegmentsLoaded {
            request_id: 1,
            result: Ok(vec![(1_700_001_000, 1_700_002_000)]),
        },
    );
}

fn open_unlisted(st: &mut AppState, id: &DeviceId) {
    update(
        st,
        Msg::OpenPlayback {
            device: id.clone(),
            day: (2026, 11, 24),
            day_start_unix: 1_700_000_000,
        },
    );
}

#[test]
fn an_alarm_opened_before_the_list_plays_when_the_list_arrives() {
    let id = DeviceId::lan("a");
    let mut st = state_with(&id);
    open_unlisted(&mut st, &id);
    update(&mut st, Msg::PlaybackAlarm(1_700_001_200));
    assert!(st.playback.as_ref().unwrap().playing.is_none());
    let fx = update(&mut st, loaded(1, vec![(1_700_001_000, 1_700_002_000)]));
    assert!(matches!(
        fx.last(),
        Some(Effect::PlaybackOpen {
            from_unix: 1_700_001_195,
            to_unix: 1_700_002_000,
            ..
        })
    ));
    assert_eq!(
        st.playback.as_ref().unwrap().playing,
        Some((1_700_001_195, 1_700_002_000))
    );
}

#[test]
fn an_event_plays_from_a_few_seconds_before_but_never_before_its_recording() {
    use crate::ports::playback_seek::event_target;
    let segs = [(1_700_001_000, 1_700_002_000)];
    assert_eq!(
        event_target(&segs, 1_700_001_200),
        Some((1_700_001_195, 1_700_002_000))
    );
    // Two seconds into the recording: the pre-roll stops at its start.
    assert_eq!(
        event_target(&segs, 1_700_001_002),
        Some((1_700_001_000, 1_700_002_000))
    );
    assert_eq!(event_target(&segs, 1_700_090_000), None);
}

#[test]
fn the_lead_in_reaches_back_into_an_adjacent_or_overlapping_segment_only() {
    use crate::ports::playback_seek::event_target;
    // Touching, 1 s apart and overlapping segments are one recording.
    for (segs, end) in [
        ([(1000, 2000), (2000, 3000)], 3000),
        ([(1000, 2000), (2001, 3000)], 3000),
        // Overlap: the first segment holding the event gives the end.
        ([(1000, 2100), (2000, 3000)], 2100),
    ] {
        assert_eq!(event_target(&segs, 2002), Some((1997, end)), "{segs:?}");
    }
    // A gap larger than the tolerance stops the lead-in at the event's own segment.
    let far = [(1000, 2000), (2100, 3000)];
    assert_eq!(event_target(&far, 2102), Some((2100, 3000)));
    // A chain of adjacent segments is one recording, but the lead-in is still 5 s.
    let chain = [(1000, 1003), (1003, 1006), (1006, 1100)];
    assert_eq!(event_target(&chain, 1007), Some((1002, 1100)));
}

#[test]
fn an_alarm_arriving_after_the_list_plays_at_once() {
    let id = DeviceId::lan("a");
    let mut st = state_with(&id);
    open_playback_on(&mut st, &id);
    assert!(st.playback.as_ref().unwrap().playing.is_none());
    let fx = update(&mut st, Msg::PlaybackAlarm(1_700_001_200));
    assert!(matches!(fx.last(), Some(Effect::PlaybackOpen { .. })));
    // A second alarm message does not restart what already plays.
    assert!(update(&mut st, Msg::PlaybackAlarm(1_700_001_300)).is_empty());
}

#[test]
fn an_alarm_between_recordings_snaps_forward_and_far_ones_do_not_play() {
    let id = DeviceId::lan("a");
    let mut st = state_with(&id);
    open_unlisted(&mut st, &id);
    update(&mut st, Msg::PlaybackAlarm(1_700_000_900));
    update(&mut st, loaded(1, vec![(1_700_001_000, 1_700_002_000)]));
    assert_eq!(
        st.playback.as_ref().unwrap().playing,
        Some((1_700_001_000, 1_700_002_000))
    );

    open_unlisted(&mut st, &id);
    update(&mut st, Msg::PlaybackAlarm(1_700_050_000));
    let fx = update(&mut st, loaded(2, vec![(1_700_001_000, 1_700_002_000)]));
    assert!(fx.is_empty());
    assert!(st.playback.as_ref().unwrap().playing.is_none());
}

#[test]
fn no_alarm_means_no_autoplay() {
    let id = DeviceId::lan("a");
    let mut st = state_with(&id);
    open_unlisted(&mut st, &id);
    let fx = update(&mut st, loaded(1, vec![(1_700_001_000, 1_700_002_000)]));
    assert!(fx.is_empty());
    assert!(st.playback.as_ref().unwrap().playing.is_none());
}

#[test]
fn cloud_recordings_merge_into_the_day_and_reset_with_it() {
    let id = DeviceId::lan("a");
    let mut st = state_with(&id);
    open_playback_on(&mut st, &id);
    // A stale reply is ignored.
    update(
        &mut st,
        Msg::PlaybackCloudLoaded {
            request_id: 9,
            segments: vec![(1_700_005_000, 1_700_006_000)],
        },
    );
    assert!(st.playback.as_ref().unwrap().cloud_segments.is_empty());
    update(
        &mut st,
        Msg::PlaybackCloudLoaded {
            request_id: 1,
            segments: vec![
                (1_700_009_000, 1_700_009_500),
                (1_700_005_000, 1_700_005_000),
                (1_700_001_500, 1_700_003_000),
            ],
        },
    );
    let pb = st.playback.as_ref().unwrap();
    // SD stays as listed; cloud is sorted and empty ranges dropped.
    assert_eq!(pb.segments, vec![(1_700_001_000, 1_700_002_000)]);
    assert_eq!(
        pb.cloud_segments,
        vec![
            (1_700_001_500, 1_700_003_000),
            (1_700_009_000, 1_700_009_500)
        ]
    );
    update(
        &mut st,
        Msg::PlaybackSelectDay {
            day: (2026, 11, 25),
            day_start_unix: 1_700_086_400,
        },
    );
    assert!(st.playback.as_ref().unwrap().cloud_segments.is_empty());
}

#[test]
fn playback_snapshot_needs_a_playing_range() {
    let id = DeviceId::lan("a");
    let mut st = state_with(&id);
    open_playback_on(&mut st, &id);
    assert!(update(&mut st, Msg::PlaybackSnapshot).is_empty());
    update(
        &mut st,
        Msg::PlaybackPlay {
            from_unix: 1_700_001_000,
            to_unix: 1_700_002_000,
        },
    );
    assert!(matches!(
        update(&mut st, Msg::PlaybackSnapshot).as_slice(),
        [Effect::PlaybackSnapshot(_)]
    ));
}

#[test]
fn playback_pause_closes_the_stream_and_resume_reopens_at_the_position() {
    let id = DeviceId::lan("a");
    let mut st = state_with(&id);
    open_playback_on(&mut st, &id);
    // Nothing playing: pause and resume do nothing.
    assert!(update(&mut st, Msg::PlaybackPause(1_700_001_100)).is_empty());
    assert!(update(&mut st, Msg::PlaybackResume).is_empty());
    update(
        &mut st,
        Msg::PlaybackPlay {
            from_unix: 1_700_001_000,
            to_unix: 1_700_002_000,
        },
    );
    let fx = update(&mut st, Msg::PlaybackPause(1_700_001_100));
    assert!(matches!(fx.as_slice(), [Effect::PlaybackStop]));
    let pb = st.playback.as_ref().unwrap();
    assert_eq!(pb.paused, Some(1_700_001_100));
    assert_eq!(pb.playing, Some((1_700_001_000, 1_700_002_000)), "kept");
    // A second pause and a snapshot while paused do nothing.
    assert!(update(&mut st, Msg::PlaybackPause(1_700_001_200)).is_empty());
    assert!(update(&mut st, Msg::PlaybackSnapshot).is_empty());

    let fx = update(&mut st, Msg::PlaybackResume);
    assert!(matches!(
        fx.as_slice(),
        [Effect::PlaybackOpen {
            from_unix: 1_700_001_100,
            to_unix: 1_700_002_000,
            ..
        }]
    ));
    let pb = st.playback.as_ref().unwrap();
    assert_eq!(pb.paused, None);
    assert_eq!(pb.playing, Some((1_700_001_100, 1_700_002_000)));

    // A pause past the end is clamped; resume then starts the range over.
    update(&mut st, Msg::PlaybackPause(1_800_000_000));
    assert_eq!(st.playback.as_ref().unwrap().paused, Some(1_700_002_000));
    assert!(matches!(
        update(&mut st, Msg::PlaybackResume).as_slice(),
        [Effect::PlaybackOpen {
            from_unix: 1_700_001_100,
            to_unix: 1_700_002_000,
            ..
        }]
    ));

    // Another day clears the pause.
    update(&mut st, Msg::PlaybackPause(1_700_001_500));
    update(
        &mut st,
        Msg::PlaybackSelectDay {
            day: (2026, 11, 25),
            day_start_unix: 1_700_086_400,
        },
    );
    assert_eq!(st.playback.as_ref().unwrap().paused, None);
}

#[test]
fn reopening_the_same_range_starts_the_play_clock_over() {
    use crate::ui::playback::{PlayClock, skip_back};
    const FROM: i64 = 1_700_001_000;
    const TO: i64 = 1_700_002_000;
    let id = DeviceId::lan("a");
    let mut st = state_with(&id);
    open_playback_on(&mut st, &id);
    let mut clock = PlayClock::default();
    let mut now = 0.0;
    // Plays `secs` of frames and returns the readout.
    let mut play = |st: &AppState, clock: &mut PlayClock, secs: f64| {
        let pb = st.playback.as_ref().unwrap();
        clock.on_open(pb);
        for _ in 0..=(secs as usize) {
            clock.on_frame(now);
            now += 1.0;
        }
        now += 30.0; // Time passes between steps, paused or not.
        clock.position(st.playback.as_ref().unwrap())
    };
    let open = |st: &mut AppState, from_unix, to_unix| {
        update(st, Msg::PlaybackPlay { from_unix, to_unix });
    };

    // A: paused at the start of the range; resume reopens that same range.
    open(&mut st, FROM, TO);
    assert_eq!(play(&st, &mut clock, 0.0), Some(FROM));
    update(&mut st, Msg::PlaybackPause(FROM));
    update(&mut st, Msg::PlaybackResume);
    assert_eq!(st.playback.as_ref().unwrap().playing, Some((FROM, TO)));
    assert_eq!(play(&st, &mut clock, 0.0), Some(FROM));

    // B: paused at the end; resume plays the range from its start, so does the readout.
    open(&mut st, FROM, TO);
    assert_eq!(play(&st, &mut clock, 2_000.0), Some(TO));
    update(&mut st, Msg::PlaybackPause(TO));
    update(&mut st, Msg::PlaybackResume);
    assert_eq!(play(&st, &mut clock, 3.0), Some(FROM + 3));

    // C: back 10 s from 5 s into the recording reopens the whole recording.
    open(&mut st, FROM, TO);
    assert_eq!(play(&st, &mut clock, 5.0), Some(FROM + 5));
    let (from_unix, to_unix) = skip_back(&[(FROM, TO)], FROM + 5).unwrap();
    assert_eq!((from_unix, to_unix), (FROM, TO), "the same range");
    open(&mut st, from_unix, to_unix);
    assert_eq!(play(&st, &mut clock, 0.0), Some(FROM));
}

#[test]
fn clip_export_uses_the_timeline_selection() {
    let id = DeviceId::lan("a");
    let mut st = state_with(&id);
    open_playback_on(&mut st, &id);
    update(&mut st, Msg::PlaybackAlarm(1_700_001_200));
    // An empty range is no selection.
    update(
        &mut st,
        Msg::PlaybackSelect(Some((1_700_001_300, 1_700_001_300))),
    );
    assert_eq!(st.playback.as_ref().unwrap().selection, None);
    update(
        &mut st,
        Msg::PlaybackSelect(Some((1_700_001_300, 1_700_001_360))),
    );
    update(&mut st, Msg::OpenClipExport);
    let d = st.clip.dialog.clone().expect("dialog");
    assert_eq!((d.from.as_str(), d.to.as_str()), ("00:21:40", "00:22:40"));
    update(&mut st, Msg::PlaybackSelect(None));
    assert_eq!(st.playback.as_ref().unwrap().selection, None);
    // Another day clears the selection.
    update(
        &mut st,
        Msg::PlaybackSelect(Some((1_700_001_300, 1_700_001_360))),
    );
    update(
        &mut st,
        Msg::PlaybackSelectDay {
            day: (2026, 11, 25),
            day_start_unix: 1_700_086_400,
        },
    );
    assert_eq!(st.playback.as_ref().unwrap().selection, None);
}

#[test]
fn clip_export_defaults_to_the_alarm_and_remembers_the_folder() {
    let id = DeviceId::lan("a");
    let mut st = state_with(&id);
    assert!(
        update(&mut st, Msg::OpenClipExport).is_empty(),
        "no playback"
    );
    open_playback_on(&mut st, &id);
    update(&mut st, Msg::PlaybackAlarm(1_700_001_200));
    update(&mut st, Msg::OpenClipExport);
    let d = st.clip.dialog.clone().expect("dialog");
    assert_eq!((d.from.as_str(), d.to.as_str()), ("00:19:45", "00:20:15"));

    update(&mut st, Msg::Clip(ClipMsg::SetDir(r"E:\Clips".into())));
    let fx = update(&mut st, Msg::Clip(ClipMsg::Confirm));
    assert!(matches!(
        fx.as_slice(),
        [
            Effect::SaveConfig,
            Effect::ClipStart { device, camera, from_unix: 1_700_001_185, to_unix: 1_700_001_215, dir, .. }
        ] if device == &id && camera == "Front" && dir == Path::new(r"E:\Clips")
    ));
    assert_eq!(
        st.settings.clip_dir.as_deref(),
        Some(Path::new(r"E:\Clips"))
    );
    assert_eq!(
        st.to_config().recordings.clip_dir.as_deref(),
        Some(Path::new(r"E:\Clips"))
    );
    assert!(st.clip.busy());
    assert_eq!(
        st.playback.as_ref().unwrap().playing,
        Some((1_700_001_185, 1_700_001_215)),
        "the timeline shows the exported range"
    );

    // Closing playback cancels the export.
    let fx = update(&mut st, Msg::ClosePlayback);
    assert!(matches!(
        fx.as_slice(),
        [Effect::ClipCancel(_), Effect::PlaybackStop]
    ));
    assert!(!st.clip.busy());
}

#[test]
fn clip_confirm_without_playback_on_its_device_closes_the_dialog() {
    let id = DeviceId::lan("a");
    let mut st = state_with(&id);
    open_playback_on(&mut st, &id);
    update(&mut st, Msg::OpenClipExport);
    st.playback = None;
    assert!(update(&mut st, Msg::Clip(ClipMsg::Confirm)).is_empty());
    assert!(st.clip.dialog.is_none() && !st.clip.busy());
}

#[test]
fn a_failed_clip_banner_does_not_stack() {
    let id = DeviceId::lan("a");
    let mut st = state_with(&id);
    open_playback_on(&mut st, &id);
    for _ in 0..2 {
        update(&mut st, Msg::OpenClipExport);
        update(&mut st, Msg::Clip(ClipMsg::SetDir(r"E:\Clips".into())));
        let fx = update(&mut st, Msg::Clip(ClipMsg::Confirm));
        let seq = fx
            .iter()
            .find_map(|e| match e {
                Effect::ClipStart { seq, .. } => Some(*seq),
                _ => None,
            })
            .expect("the export starts");
        let done = Msg::Clip(ClipMsg::Done(seq, Err(crate::clip::ClipFailure::DiskFull)));
        update(&mut st, done);
    }
    assert_eq!(st.banners.len(), 1, "{:?}", st.banners);
}

#[test]
fn different_clip_failures_show_their_own_banners() {
    let id = DeviceId::lan("a");
    let mut st = state_with(&id);
    open_playback_on(&mut st, &id);
    for failure in [
        crate::clip::ClipFailure::DiskFull,
        crate::clip::ClipFailure::NoVideo,
        crate::clip::ClipFailure::DiskFull,
    ] {
        update(&mut st, Msg::OpenClipExport);
        update(&mut st, Msg::Clip(ClipMsg::SetDir(r"E:\Clips".into())));
        let fx = update(&mut st, Msg::Clip(ClipMsg::Confirm));
        let seq = fx
            .iter()
            .find_map(|e| match e {
                Effect::ClipStart { seq, .. } => Some(*seq),
                _ => None,
            })
            .expect("the export starts");
        update(&mut st, Msg::Clip(ClipMsg::Done(seq, Err(failure))));
    }
    assert_eq!(st.banners.len(), 2, "{:?}", st.banners);
    assert_ne!(st.banners[0], st.banners[1]);
}
