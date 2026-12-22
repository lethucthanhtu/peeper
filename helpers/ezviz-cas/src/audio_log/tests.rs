use std::cell::RefCell;
use std::rc::Rc;

use super::*;
use crate::crypto::{HeaderMode, StreamKey};
use crate::framing::RecordType;
use crate::imkh;
use crate::ps::synth::{pack, pes, psm};
use crate::redact::Secret;
use crate::stream::Pipeline;
use crate::stream::tests::{idr, p_frame, records};

mod lines;
mod rtp;

type Lines = Rc<RefCell<Vec<String>>>;

const ADTS: &[u8] = &[0xff, 0xf1, 0x60, 0x40, 0x03];

fn capture() -> (AudioLog, Lines) {
    let lines = Lines::default();
    let out = Rc::clone(&lines);
    let log = AudioLog::new(Box::new(move |l| out.borrow_mut().push(l.to_string())));
    (log, lines)
}

/// Runs VTM bodies through a pipeline; returns the audio records and every logged line.
fn run(bodies: &[Vec<u8>], key: Option<StreamKey>) -> (Vec<(RecordType, Vec<u8>)>, Vec<String>) {
    let (log, lines) = capture();
    let mut p = Pipeline::new(Vec::new(), None, key);
    p.audio = log;
    for b in bodies {
        p.push(b).unwrap();
    }
    p.finish().unwrap();
    let mut recs = records(&p.sink.into_inner());
    recs.retain(|r| matches!(r.0, RecordType::Aac | RecordType::Mulaw | RecordType::Alaw));
    drop(p.audio);
    let lines = lines.borrow().clone();
    (recs, lines)
}

/// A program stream with two audio packets after the first keyframe is complete. `psm_audio`
/// is the stream type the PSM gives the audio; `None` leaves the audio out of the PSM.
fn ps(imkh_audio: Option<u16>, psm_audio: Option<u8>, video: &[u8], audio: &[u8]) -> Vec<Vec<u8>> {
    let mut s = Vec::new();
    if let Some(a) = imkh_audio {
        s.extend(imkh::synth(2, 1, a));
    }
    s.extend(pack());
    let mut map = vec![(0x1b, 0xe0)];
    map.extend(psm_audio.map(|t| (t, 0xc0)));
    s.extend(psm(&map));
    s.extend(pes(0xe0, Some(90_000), video));
    s.extend(pack());
    s.extend(pes(0xe0, Some(93_600), &p_frame()));
    for pts in [93_600, 95_400] {
        s.extend(pes(0xc0, Some(pts), audio));
    }
    s.extend(pack());
    s.extend(pes(0xe0, Some(97_200), &p_frame()));
    vec![s]
}

#[test]
fn g711_without_any_hint_is_dropped_and_logged() {
    let (recs, lines) = run(&ps(None, None, &idr(), &[0xd5; 160]), None);
    assert!(recs.is_empty());
    assert_eq!(
        lines,
        [
            "audio container ps, no imkh",
            "audio codec unknown, no type",
            "audio dropped: unknown codec 0x0000",
            "audio dropped 2 in total: unknown codec 0x0000",
        ]
    );
}

#[test]
fn g711_named_only_by_imkh_is_sent() {
    for (id, ty, name) in [
        (0x7110, RecordType::Mulaw, "mulaw"),
        (0x7111, RecordType::Alaw, "alaw"),
    ] {
        let (recs, lines) = run(&ps(Some(id), None, &idr(), &[0xd5; 160]), None);
        assert_eq!(recs, vec![(ty, vec![0xd5; 160]); 2]);
        assert_eq!(
            lines,
            [
                format!("audio container ps, imkh 0x{id:04x}"),
                format!("audio codec {name}, no type"),
                "audio sent 2 in total".to_string(),
            ]
        );
    }
}

#[test]
fn g726_is_dropped_with_its_codec_number() {
    // Named by the IMKH header.
    let (recs, lines) = run(&ps(Some(0x7260), Some(0x96), &idr(), &[0x11; 80]), None);
    assert!(recs.is_empty());
    assert_eq!(
        lines,
        [
            "audio container ps, imkh 0x7260",
            "audio codec unknown, type 0x96",
            "audio dropped: unknown codec 0x7260",
            "audio dropped 2 in total: unknown codec 0x7260",
        ]
    );
    // Named by the PSM only.
    for imkh_audio in [None, Some(0)] {
        let (recs, lines) = run(&ps(imkh_audio, Some(0x96), &idr(), &[0x11; 80]), None);
        assert!(recs.is_empty());
        assert_eq!(lines[2], "audio dropped: unknown stream type 0x96");
    }
}

#[test]
fn a_map_that_comes_after_the_first_audio_packet_changes_the_codec() {
    // All in one body: each packet keeps the type that was known when it was read.
    let mut s = ps(None, None, &idr(), &[0xd5; 160]).concat();
    s.extend(psm(&[(0x1b, 0xe0), (0x90, 0xc0)]));
    s.extend(pes(0xc0, Some(97_200), &[0xd5; 160]));
    let (recs, lines) = run(&[s], None);
    assert_eq!(recs, [(RecordType::Alaw, vec![0xd5; 160])]);
    assert_eq!(lines[1], "audio codec unknown, no type");
    assert_eq!(lines[3], "audio codec alaw, type 0x90");
}

#[test]
fn private_stream_is_counted() {
    let mut bodies = ps(None, Some(0x0f), &idr(), ADTS);
    bodies.push(pes(0xbd, None, &[1; 20]));
    bodies.push(pes(0xbd, None, &[1; 20]));
    let (recs, lines) = run(&bodies, None);
    assert_eq!(recs.len(), 2);
    assert!(lines.contains(&"audio dropped: private stream 0xbd (may not be audio)".to_string()));
    assert!(
        lines.contains(
            &"audio dropped 2 in total: private stream 0xbd (may not be audio)".to_string()
        )
    );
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
fn aac_of_an_encrypted_stream_needs_the_right_key() {
    let key = |code| StreamKey::from_code(&Secret::new(code));
    let mut video = idr();
    key("ABCDEF").encrypt_video_au(&mut video, HeaderMode::H264Clear);
    for (k, reason) in [
        (None, "aac encrypted, no key"),
        (Some(key("ZZZZZZ")), "aac encrypted, wrong key"),
    ] {
        let (recs, lines) = run(&ps(None, Some(0x0f), &video, ADTS), k);
        assert!(recs.is_empty());
        assert_eq!(lines[2], format!("audio dropped: {reason}"));
    }
    let (recs, _) = run(&ps(None, Some(0x0f), &video, ADTS), Some(key("ABCDEF")));
    assert_eq!(recs.len(), 2);
}

#[test]
fn aac_is_reported_as_encrypted_when_no_parameter_set_is_readable() {
    let key = StreamKey::from_code(&Secret::new("ABCDEF"));
    let mut video = idr();
    key.encrypt_video_au(&mut video, HeaderMode::Encrypted);
    let mut s = [pack(), psm(&[(0x1b, 0xe0), (0x0f, 0xc0)])].concat();
    for i in 0..70 {
        s.extend(pes(0xe0, Some(90_000 + i * 3600), &video));
        s.extend(pes(0xc0, Some(90_000 + i * 3600), ADTS));
    }
    let (recs, lines) = run(&[s], None);
    assert!(recs.is_empty());
    assert_eq!(lines[2], "audio dropped: aac before encryption is known");
    assert_eq!(lines[3], "audio dropped: aac encrypted, no key");
}

#[test]
fn audio_before_the_first_keyframe_is_logged() {
    let (recs, lines) = run(&ps(None, Some(0x90), &p_frame(), &[0xd5; 160]), None);
    assert!(recs.is_empty());
    assert_eq!(lines[2], "audio dropped: before first keyframe");
}

#[test]
fn each_reason_is_logged_first_then_at_a_thousand_then_at_the_end() {
    let (mut log, lines) = capture();
    for _ in 0..1500 {
        log.dropped(DropReason::RtpPayload(104), 1);
    }
    log.dropped(DropReason::PrivateStream, 0);
    drop(log);
    assert_eq!(
        *lines.borrow(),
        [
            "audio dropped: rtp payload type 104 (may not be audio)",
            "audio dropped 1000 in total: rtp payload type 104 (may not be audio)",
            "audio dropped 1500 in total: rtp payload type 104 (may not be audio)",
        ]
    );
}

#[test]
fn a_hostile_stream_cannot_flood_the_log() {
    let (mut log, lines) = capture();
    for pt in 0..=127 {
        log.dropped(DropReason::RtpPayload(pt), 1);
        log.seen(AudioCodec::Other(0), Some(pt));
    }
    // The fixed reasons do not count against the limit.
    log.dropped(DropReason::AacNoKey, 1);
    assert_eq!(
        lines.borrow().last().unwrap(),
        "audio dropped: aac encrypted, no key"
    );
    drop(log);
    assert_eq!(
        lines.borrow().len(),
        2 * (MAX_NUMBERED + 1) + usize::from(MAX_CODEC_LINES)
    );
}
