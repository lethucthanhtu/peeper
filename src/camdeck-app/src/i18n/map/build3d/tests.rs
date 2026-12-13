use super::*;
use crate::build3d::gate::{MIN_FREE_DISK_BYTES, MIN_LOGICAL_CPUS, MIN_RAM_BYTES};

const ALL: [Word; 15] = [
    Word::Title,
    Word::Intro,
    Word::Start,
    Word::Retry,
    Word::Cancel,
    Word::CancelHint,
    Word::ProgressName,
    Word::Starting,
    Word::Installing,
    Word::Checking,
    Word::Ready,
    Word::Done,
    Word::FailedLead,
    Word::Unchanged,
    Word::StageOther,
];

fn errors() -> Vec<Build3dError> {
    vec![
        Build3dError::Missing,
        Build3dError::Start,
        Build3dError::Timeout,
        Build3dError::Ended,
        Build3dError::Protocol,
        Build3dError::VersionMismatch { found: 9 },
        Build3dError::Failed(None),
        Build3dError::Failed(Some(FailReason::BadRequest)),
        Build3dError::Failed(Some(FailReason::UnsupportedVersion)),
        Build3dError::Failed(Some(FailReason::BadSite)),
        Build3dError::Failed(Some(FailReason::Timeout)),
        Build3dError::Failed(Some(FailReason::Io)),
        Build3dError::BadResult,
        Build3dError::Site,
        Build3dError::Stale,
        Build3dError::Install,
        Build3dError::Unsaved,
        Build3dError::Cancelled,
        Build3dError::Busy,
    ]
}

fn blockers() -> Vec<Blocker> {
    vec![
        Blocker::Checking,
        Blocker::Unmeasured(ProbeError::Cpus),
        Blocker::Unmeasured(ProbeError::Memory),
        Blocker::Unmeasured(ProbeError::Disk),
        Blocker::Refused(Refusal::TooFewCpus { have: 2, need: 4 }),
        Blocker::Refused(Refusal::TooLittleRam {
            have: 4_000_000_000,
            need: 8_000_000_000,
        }),
        Blocker::Refused(Refusal::TooLittleDisk {
            have: 1_500_000_000,
            need: 3_000_000_000,
        }),
        Blocker::Deferred(Deferral::OnBattery),
        Blocker::NoMap,
        Blocker::ReadOnly,
        Blocker::Busy,
    ]
}

#[test]
fn every_word_is_said_in_both_languages() {
    for word in ALL {
        assert!(!t_in(Lang::En, word).is_empty(), "{word:?}");
        assert!(!t_in(Lang::Vi, word).is_empty(), "{word:?}");
        assert_ne!(t_in(Lang::En, word), t_in(Lang::Vi, word), "{word:?}");
    }
}

#[test]
fn every_blocker_and_error_is_worded_in_both_languages_without_code() {
    for lang in [Lang::En, Lang::Vi] {
        for why in blockers() {
            let text = blocker_in(lang, why);
            assert!(
                !text.is_empty() && !text.contains("::") && !text.contains('{'),
                "{why:?}: {text}"
            );
        }
        for error in errors() {
            let text = failure_in(lang, &error);
            assert!(
                !text.contains("::") && !text.contains('{'),
                "{error:?}: {text}"
            );
            // Only an unsaved result, kept in memory after an edit, may not say the map is as it was.
            let says_unchanged = text.contains(t_in(lang, Word::Unchanged));
            assert_eq!(says_unchanged, error != Build3dError::Unsaved, "{error:?}");
        }
    }
    assert_ne!(
        failure_in(Lang::En, &Build3dError::Stale),
        failure_in(Lang::Vi, &Build3dError::Stale)
    );
}

#[test]
fn a_refusal_names_what_the_pc_has_and_what_the_build_needs() {
    let cpus = blocker_in(
        Lang::En,
        Blocker::Refused(Refusal::TooFewCpus { have: 2, need: 4 }),
    );
    assert_eq!(cpus, "This PC has 2 processors; the 3D build needs 4.");
    let ram = blocker_in(
        Lang::En,
        Blocker::Refused(Refusal::TooLittleRam {
            have: 4_000_000_000,
            need: 8_000_000_000,
        }),
    );
    assert_eq!(
        ram,
        "This PC has 4.0 GB of memory; the 3D build needs 8.0 GB."
    );
}

#[test]
fn the_intro_quotes_the_gate_minimums() {
    assert_eq!(MIN_LOGICAL_CPUS, 4);
    assert_eq!(MIN_RAM_BYTES, 8_000_000_000);
    assert_eq!(MIN_FREE_DISK_BYTES, 3_000_000_000);
    for lang in [Lang::En, Lang::Vi] {
        let intro = t_in(lang, Word::Intro);
        assert!(
            intro.contains("4 ") && intro.contains("8 GB") && intro.contains("3 GB"),
            "{intro}"
        );
    }
}

#[test]
fn progress_and_eta_read_as_plain_numbers() {
    assert_eq!(progress_line("Reading", 0.404), "Reading, 40 %");
    assert_eq!(progress_line("Reading", 7.0), "Reading, 100 %");
    assert_eq!(eta_in(Lang::En, 1), "About 1 minute left.");
    assert_eq!(eta_in(Lang::En, 61), "About 2 minutes left.");
    assert_eq!(eta_in(Lang::Vi, 0), "Còn khoảng 1 phút.");
}

#[test]
fn an_unknown_stage_gets_a_general_phrase_not_its_code() {
    assert_eq!(
        stage_in(Lang::En, "geometry"),
        "Finding walls and buildings"
    );
    assert_eq!(stage_in(Lang::En, "zzz"), t_in(Lang::En, Word::StageOther));
    assert_eq!(stage_in(Lang::Vi, "zzz"), t_in(Lang::Vi, Word::StageOther));
}
