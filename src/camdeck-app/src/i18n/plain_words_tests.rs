//! Everyday screens lead with plain words; the technical name (RTSP, ONVIF, sync keys) follows
//! as a secondary detail.

use super::{Key, Lang, tr};

#[test]
fn the_add_camera_intro_says_which_cameras_need_no_account() {
    assert_eq!(
        tr(Lang::En, Key::AddCamLead),
        "LAN cameras need no account. Vendor bridges use the vendor's cloud."
    );
    let vi = tr(Lang::Vi, Key::AddCamLead);
    assert!(vi.contains("không cần tài khoản"), "{vi}");
    assert!(vi.contains("đám mây của hãng"), "{vi}");
}

/// Each key with the technical term its text may only mention after plain words.
const TERM_AFTER_WORDS: &[(Key, &str)] = &[
    (Key::AddCamRtspPort, "RTSP"),
    (Key::AddCamOnvifPort, "ONVIF"),
    (Key::AddCamMethodManualDesc, "RTSP"),
    (Key::AddCamPresetHintGeneric, "RTSP"),
    (Key::AddCamPresetHintEzviz, "RTSP"),
    (Key::AddCamBrandGeneric, "RTSP"),
    (Key::AddCamScanTipOnvif, "ONVIF"),
    (Key::TileHintImageEncryption, "RTSP"),
    (Key::ImageEncryptionDetail, "RTSP"),
    (Key::SideLanName, "LAN"),
];

#[test]
fn technical_terms_follow_plain_words_in_brackets() {
    for lang in Lang::ALL {
        for &(key, term) in TERM_AFTER_WORDS {
            let text = tr(*lang, key);
            let bracketed = format!("({term})");
            assert!(
                text.contains(&bracketed),
                "{lang:?} {key:?} lacks {bracketed}: {text}"
            );
            assert!(
                !text.starts_with(term),
                "{lang:?} {key:?} opens with {term}: {text}"
            );
            assert!(
                !text.contains("LAN / ONVIF"),
                "{lang:?} {key:?} still shows the protocol pair: {text}"
            );
        }
    }
}

#[test]
fn forgetting_sync_data_says_what_happens_before_naming_the_keys() {
    for (key, en, vi) in [
        (
            Key::SyncForgetDataHint,
            "Disconnects this PC from sync",
            "Ngắt",
        ),
        (
            Key::SyncForgetLocalAsk,
            "Disconnect this PC from sync",
            "Ngắt",
        ),
    ] {
        let (e, v) = (tr(Lang::En, key), tr(Lang::Vi, key));
        assert!(e.starts_with(en), "{key:?}: {e}");
        assert!(e.contains("sync keys"), "{key:?}: {e}");
        assert!(v.starts_with(vi), "{key:?}: {v}");
        assert!(v.to_lowercase().contains("khóa đồng bộ"), "{key:?}: {v}");
    }
}

#[test]
fn the_decoder_settings_do_not_ask_the_user_to_know_what_decoding_is() {
    for key in [
        Key::DecodeReasonOpenFailed,
        Key::DecodeReasonNoFirstFrame,
        Key::SettingsDecodeAdapter,
    ] {
        let en = tr(Lang::En, key).to_lowercase();
        let vi = tr(Lang::Vi, key).to_lowercase();
        assert!(!en.contains("decoder"), "{key:?}: {en}");
        assert!(!vi.contains("giải mã"), "{key:?}: {vi}");
    }
}
