use super::*;
use crate::rtp::synth::{h264_au, packet};

fn rtp(audio: Vec<Vec<u8>>) -> Vec<Vec<u8>> {
    let mut seq = 1;
    let mut bodies = h264_au(&idr(), &mut seq, 0, 100);
    bodies.extend(audio);
    bodies.extend(h264_au(&p_frame(), &mut seq, 3600, 100));
    bodies
}

#[test]
fn rtp_g711_payload_types_are_sent_as_audio() {
    for (pt, ty, name) in [
        (0, RecordType::Mulaw, "mulaw"),
        (8, RecordType::Alaw, "alaw"),
    ] {
        let (recs, lines) = run(&rtp(vec![packet(pt, false, 900, 5, &[0x55; 160])]), None);
        assert_eq!(recs, [(ty, vec![0x55; 160])]);
        assert_eq!(
            lines,
            [
                "audio container rtp, no imkh".to_string(),
                format!("audio codec {name}, type 0x{pt:02x}"),
                "audio sent 1 in total".to_string(),
            ]
        );
    }
}

#[test]
fn other_rtp_payload_types_are_dropped_and_logged() {
    let audio = vec![
        packet(104, true, 9, 0, ADTS),
        packet(104, true, 10, 0, ADTS),
    ];
    let (recs, lines) = run(&rtp(audio), None);
    assert!(recs.is_empty());
    assert_eq!(
        lines,
        [
            "audio container rtp, no imkh",
            "audio dropped: rtp payload type 104 (may not be audio)",
            "audio dropped 2 in total: rtp payload type 104 (may not be audio)",
        ]
    );
}

#[test]
fn rtp_after_an_imkh_header_logs_its_codec() {
    let mut bodies = vec![imkh::synth(4, 1, 0x7221).to_vec()];
    bodies.extend(rtp(vec![packet(104, true, 9, 0, &[1; 80])]));
    let (recs, lines) = run(&bodies, None);
    assert!(recs.is_empty());
    assert_eq!(lines[0], "audio container rtp, imkh 0x7221");
    assert_eq!(
        lines[1],
        "audio dropped: rtp payload type 104 (may not be audio)"
    );
}
