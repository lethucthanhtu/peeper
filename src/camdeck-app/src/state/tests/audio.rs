//! Reducer tests: Live audio and talk.

use super::*;

#[test]
fn only_one_tile_plays_audio_at_a_time() {
    let a = DeviceId::lan("a");
    let b = DeviceId::lan("b");
    let mut st = state_with(&a);
    st.cameras.push(CameraView {
        id: b.clone(),
        ..st.cameras[0].clone()
    });
    assert_eq!(st.audio.on, None, "every tile starts muted");

    assert!(update(&mut st, Msg::ToggleAudio(a.clone())).is_empty());
    assert!(st.audio.plays(&a));
    // Unmuting another tile mutes the first.
    update(&mut st, Msg::ToggleAudio(b.clone()));
    assert!(st.audio.plays(&b) && !st.audio.plays(&a));
    // Toggling the playing tile mutes it.
    update(&mut st, Msg::ToggleAudio(b.clone()));
    assert_eq!(st.audio.on, None);
    // Unknown tiles are ignored.
    update(&mut st, Msg::ToggleAudio(DeviceId::lan("missing")));
    assert_eq!(st.audio.on, None);
}

#[test]
fn hidden_removed_or_playback_mutes_the_playing_tile() {
    let a = DeviceId::lan("a");
    let b = DeviceId::lan("b");
    let mut st = state_with(&a);

    update(&mut st, Msg::ToggleAudio(a.clone()));
    // Another tile hiding changes nothing.
    update(&mut st, Msg::StopAudio(b));
    assert!(st.audio.plays(&a));
    update(&mut st, Msg::StopAudio(a.clone()));
    assert_eq!(st.audio.on, None, "a hidden tile stays muted");

    update(&mut st, Msg::ToggleAudio(a.clone()));
    update(
        &mut st,
        Msg::OpenPlayback {
            device: a.clone(),
            day: (2026, 11, 24),
            day_start_unix: 1_700_000_000,
        },
    );
    assert_eq!(st.audio.on, None, "playback hides the live tiles");

    update(&mut st, Msg::ToggleAudio(a.clone()));
    update(&mut st, Msg::SetVolume(a.clone(), 0.4));
    update(&mut st, Msg::RemoveCamera(a.clone()));
    assert_eq!(st.audio.on, None);
    assert_eq!(st.audio.volume(&a), 1.0, "volume is forgotten too");
}

#[test]
fn talk_hold_starts_stops_and_reports_failures() {
    use crate::talk::{TalkFailure, TalkUpdate};
    let a = DeviceId::lan("a");
    let mut st = state_with(&a);
    assert!(update(&mut st, Msg::TalkHold(Some(DeviceId::lan("missing")))).is_empty());
    let fx = update(&mut st, Msg::TalkHold(Some(a.clone())));
    assert!(matches!(&fx[..], [Effect::StartTalk(id, 1)] if *id == a));
    let fx = update(&mut st, Msg::TalkHold(None));
    assert!(matches!(&fx[..], [Effect::StopTalk(id)] if *id == a));

    update(&mut st, Msg::TalkHold(Some(a.clone())));
    update(
        &mut st,
        Msg::TalkUpdate(a.clone(), 2, TalkUpdate::Failed(TalkFailure::MicMissing)),
    );
    assert!(!st.talk.is_on(&a));
    assert!(
        st.banners
            .iter()
            .any(|b| b.kind == BannerKind::Error && b.text.contains("micro"))
    );
    let fx = update(&mut st, Msg::TalkHold(None));
    assert!(fx.is_empty(), "a failed talk has nothing to stop");
    let fx = update(&mut st, Msg::TalkHold(Some(a.clone())));
    assert!(fx.is_empty(), "a press right after a failure waits");

    let mut st = state_with(&a);
    update(&mut st, Msg::TalkHold(Some(a.clone())));
    update(&mut st, Msg::RemoveCamera(a.clone()));
    assert!(!st.talk.is_on(&a), "the tile teardown ends the talk");
}

#[test]
fn volume_is_per_tile_and_clamped() {
    let a = DeviceId::lan("a");
    let mut st = state_with(&a);
    assert_eq!(st.audio.volume(&a), 1.0);
    update(&mut st, Msg::SetVolume(a.clone(), 0.25));
    assert_eq!(st.audio.volume(&a), 0.25);
    update(&mut st, Msg::SetVolume(a.clone(), 3.0));
    assert_eq!(st.audio.volume(&a), 1.0);
    update(&mut st, Msg::SetVolume(a.clone(), f32::NAN));
    assert_eq!(st.audio.volume(&a), 1.0);
    update(&mut st, Msg::SetVolume(DeviceId::lan("missing"), 0.1));
    assert_eq!(st.audio.volume(&DeviceId::lan("missing")), 1.0);
}

#[test]
fn removing_the_talking_camera_clears_its_talk_mute() {
    let a = DeviceId::lan("a");
    let mut st = state_with(&a);
    update(&mut st, Msg::TalkHold(Some(a.clone())));
    update(
        &mut st,
        Msg::TalkUpdate(a.clone(), 1, crate::talk::TalkUpdate::Talking),
    );
    update(&mut st, Msg::ToggleAudio(a.clone()));
    assert_eq!(st.audio.talk_muted, Some(a.clone()));
    update(&mut st, Msg::RemoveCamera(a));
    assert_eq!(st.audio.talk_muted, None);
}
