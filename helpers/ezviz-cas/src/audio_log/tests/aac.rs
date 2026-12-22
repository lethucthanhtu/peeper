//! AAC is encrypted along with the video, so why it is dropped follows the video key state.

use super::*;
use crate::crypto::HeaderMode;
use crate::redact::Secret;

const UNDECIDED: &str = "audio dropped: aac before encryption is known";

fn key(code: &str) -> StreamKey {
    StreamKey::from_code(&Secret::new(code))
}

fn encrypted_idr(code: &str, mode: HeaderMode) -> Vec<u8> {
    let mut video = idr();
    key(code).encrypt_video_au(&mut video, mode);
    video
}

/// A program stream with one AAC packet after each video access unit.
fn aac_after_each(videos: &[Vec<u8>]) -> Vec<Vec<u8>> {
    let mut s = [pack(), psm(&[(0x1b, 0xe0), (0x0f, 0xc0)])].concat();
    for (pts, video) in (90_000..).step_by(3600).zip(videos) {
        s.extend(pes(0xe0, Some(pts), video));
        s.extend(pes(0xc0, Some(pts), ADTS));
    }
    vec![s]
}

#[test]
fn aac_while_encryption_is_undecided_is_dropped_and_logged() {
    // No parameter set yet: nothing says whether the stream is encrypted.
    let (recs, lines) = run(&ps(None, Some(0x0f), &p_frame(), ADTS), None);
    assert!(recs.is_empty());
    assert_eq!(
        lines,
        [
            "audio container ps, no imkh",
            "audio codec aac, type 0x0f",
            "audio dropped: aac before encryption is known",
            "audio dropped 2 in total: aac before encryption is known",
        ]
    );
}

#[test]
fn aac_of_an_encrypted_stream_is_sent_with_the_right_key() {
    let video = encrypted_idr("ABCDEF", HeaderMode::H264Clear);
    let (recs, _) = run(&ps(None, Some(0x0f), &video, ADTS), Some(key("ABCDEF")));
    assert_eq!(recs.len(), 2);
}

#[test]
fn a_key_that_works_on_a_later_parameter_set_is_not_called_wrong() {
    let right = encrypted_idr("ABCDEF", HeaderMode::H264Clear);
    let videos = [
        encrypted_idr("ZZZZZZ", HeaderMode::H264Clear),
        p_frame(),
        right.clone(),
        right,
        p_frame(),
    ];
    let (recs, lines) = run(&aac_after_each(&videos), Some(key("ABCDEF")));
    assert!(!recs.is_empty());
    assert_eq!(lines[2], UNDECIDED);
    assert!(!lines.iter().any(|l| l.contains("key")), "{lines:?}");
}

#[test]
fn a_clear_parameter_set_after_a_broken_one_is_not_called_encrypted() {
    let videos = [
        encrypted_idr("ZZZZZZ", HeaderMode::H264Clear),
        p_frame(),
        idr(),
        idr(),
    ];
    let (recs, lines) = run(&aac_after_each(&videos), None);
    assert!(!recs.is_empty());
    assert_eq!(lines[2], UNDECIDED);
    assert!(!lines.iter().any(|l| l.contains("encrypted")), "{lines:?}");
}

#[test]
fn the_key_is_blamed_once_no_parameter_set_became_readable() {
    for mode in [HeaderMode::H264Clear, HeaderMode::Encrypted] {
        let bodies = aac_after_each(&vec![encrypted_idr("ABCDEF", mode); 70]);
        for (k, reason) in [
            (None, "aac encrypted, no key"),
            (Some(key("ZZZZZZ")), "aac encrypted, wrong key"),
        ] {
            let (recs, lines) = run(&bodies, k);
            assert!(recs.is_empty());
            assert_eq!(lines[2], UNDECIDED);
            assert_eq!(lines[3], format!("audio dropped: {reason}"));
        }
    }
}
