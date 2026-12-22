use super::*;

/// Every reason once. The match has no wildcard, so a new reason must be added here.
fn next_reason(r: DropReason) -> Option<DropReason> {
    Some(match r {
        DropReason::UnknownCodec(_) => DropReason::StreamType(0x96),
        DropReason::StreamType(_) => DropReason::RtpPayload(104),
        DropReason::RtpPayload(_) => DropReason::PrivateStream,
        DropReason::PrivateStream => DropReason::AacUndecided,
        DropReason::AacUndecided => DropReason::AacNoKey,
        DropReason::AacNoKey => DropReason::AacWrongKey,
        DropReason::AacWrongKey => DropReason::BeforeKeyframe,
        DropReason::BeforeKeyframe => return None,
    })
}

/// The bridge tests read the same file, so a form it does not forward fails there.
#[test]
fn lines_txt_holds_every_form() {
    let (mut log, lines) = capture();
    let header = imkh::parse(&imkh::synth(2, 1, 0x7111));
    log.container("ps", header.as_ref());
    log.container("rtp", None);
    for codec in [AudioCodec::Aac, AudioCodec::Mulaw, AudioCodec::Alaw] {
        log.seen(codec, Some(0x90));
    }
    log.seen(AudioCodec::None, None);
    log.sent();
    let first = DropReason::UnknownCodec(0x7260);
    for reason in std::iter::successors(Some(first), |r| next_reason(*r)) {
        log.dropped(reason, 1);
    }
    drop(log);
    let listed: Vec<&str> = include_str!("../lines.txt").lines().collect();
    assert_eq!(*lines.borrow(), listed);
}
