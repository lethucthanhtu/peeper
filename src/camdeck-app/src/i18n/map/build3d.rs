//! Words for the first 3D build on the Map screen (ADR-0073): the offer, the reason when it is
//! not offered, the progress, and the end of a run in plain words.
//!
//! Kept out of the big per-language tables, which may not grow. Every text names no file, code
//! or helper command; a failure says what happened to the 2D map.

use camdeck_pano::protocol::build3d::FailReason;

use crate::build3d::{Blocker, Build3dError, Deferral, ProbeError, Refusal};
use crate::i18n::{Lang, current};

/// A fixed phrase of the 3D build.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Word {
    /// The section title.
    Title,
    /// What the build does and how long it takes.
    Intro,
    /// The start button.
    Start,
    /// The start button after a failed or stopped run.
    Retry,
    /// Stops the running build.
    Cancel,
    /// Said under Cancel: the progress is kept.
    CancelHint,
    /// The progress bar's name for a screen reader.
    ProgressName,
    /// The helper is being started.
    Starting,
    /// The finished map is being saved.
    Installing,
    /// The PC is being measured.
    Checking,
    /// The PC can build; said above the start button.
    Ready,
    /// The build ended and the 3D map is installed.
    Done,
    /// The lead of every failure line.
    FailedLead,
    /// Said after a failure: the 2D map is as it was.
    Unchanged,
    /// A stage the app has no word for.
    StageOther,
}

/// `word` in the app language.
pub fn t(word: Word) -> &'static str {
    t_in(current(), word)
}

/// `word` in a chosen language.
pub fn t_in(lang: Lang, word: Word) -> &'static str {
    match lang {
        Lang::En => en(word),
        Lang::Vi => vi(word),
    }
}

fn en(word: Word) -> &'static str {
    match word {
        Word::Title => "3D map",
        Word::Intro => {
            "Builds walls, buildings and camera heights from the 2D map. It needs 4 processors, 8 GB of memory and 3 GB of free disk space, and can take up to an hour."
        }
        Word::Start => "Build 3D map",
        Word::Retry => "Try the 3D build again",
        Word::Cancel => "Cancel the 3D build",
        Word::CancelHint => "What is done is kept, so the next build continues from there.",
        Word::ProgressName => "3D build progress",
        Word::Starting => "Starting the 3D build...",
        Word::Installing => "Saving the 3D map...",
        Word::Checking => "Checking this PC...",
        Word::Ready => "This PC can build the 3D map.",
        Word::Done => "The 3D map is ready. Choose 3D above the map to see it.",
        Word::FailedLead => "The 3D build did not finish:",
        Word::Unchanged => "The 2D map is as it was.",
        Word::StageOther => "Building the 3D map",
    }
}

fn vi(word: Word) -> &'static str {
    match word {
        Word::Title => "Bản đồ 3D",
        Word::Intro => {
            "Tạo tường, tòa nhà và độ cao camera từ bản đồ 2D. Cần 4 bộ xử lý, 8 GB bộ nhớ và 3 GB ổ đĩa trống, có thể mất tới một giờ."
        }
        Word::Start => "Tạo bản đồ 3D",
        Word::Retry => "Thử tạo lại bản đồ 3D",
        Word::Cancel => "Hủy tạo bản đồ 3D",
        Word::CancelHint => "Phần đã làm được giữ lại, lần sau sẽ làm tiếp từ đó.",
        Word::ProgressName => "Tiến độ tạo bản đồ 3D",
        Word::Starting => "Đang khởi động công cụ tạo 3D...",
        Word::Installing => "Đang lưu bản đồ 3D...",
        Word::Checking => "Đang kiểm tra máy tính này...",
        Word::Ready => "Máy tính này có thể tạo bản đồ 3D.",
        Word::Done => "Bản đồ 3D đã xong. Chọn 3D phía trên bản đồ để xem.",
        Word::FailedLead => "Chưa tạo xong bản đồ 3D:",
        Word::Unchanged => "Bản đồ 2D vẫn như cũ.",
        Word::StageOther => "Đang tạo bản đồ 3D",
    }
}

/// The stage the helper reports, in words; an unknown stage gets a general phrase.
pub fn stage(stage: &str) -> &'static str {
    stage_in(current(), stage)
}

/// Same as [`stage`], in a chosen language.
pub fn stage_in(lang: Lang, stage: &str) -> &'static str {
    match (lang, stage) {
        (Lang::En, "site") => "Reading the 2D map",
        (Lang::Vi, "site") => "Đang đọc bản đồ 2D",
        (Lang::En, "geometry") => "Finding walls and buildings",
        (Lang::Vi, "geometry") => "Đang tìm tường và tòa nhà",
        _ => t_in(lang, Word::StageOther),
    }
}

/// "Finding walls and buildings, 40 %".
pub fn progress_line(stage_name: &str, fraction: f32) -> String {
    let percent = (fraction.clamp(0.0, 1.0) * 100.0).round() as u32;
    format!("{stage_name}, {percent} %")
}

/// "About 2 minutes left." for an estimate in seconds, rounded up to whole minutes.
pub fn eta(eta_s: u32) -> String {
    eta_in(current(), eta_s)
}

/// Same as [`eta`], in a chosen language.
pub fn eta_in(lang: Lang, eta_s: u32) -> String {
    let minutes = eta_s.div_ceil(60).max(1);
    match (lang, minutes) {
        (Lang::En, 1) => "About 1 minute left.".to_owned(),
        (Lang::En, m) => format!("About {m} minutes left."),
        (Lang::Vi, m) => format!("Còn khoảng {m} phút."),
    }
}

/// Why the start button is off, in words.
pub fn blocker(why: Blocker) -> String {
    blocker_in(current(), why)
}

/// Same as [`blocker`], in a chosen language.
pub fn blocker_in(lang: Lang, why: Blocker) -> String {
    match why {
        Blocker::Checking => t_in(lang, Word::Checking).to_owned(),
        Blocker::Unmeasured(e) => unmeasured(lang, e),
        Blocker::Refused(r) => refusal(lang, r),
        Blocker::Deferred(Deferral::OnBattery) => match lang {
            Lang::En => {
                "This PC is on battery. Plug it in to build the 3D map; the build works the processor hard for a long time."
                    .to_owned()
            }
            Lang::Vi => {
                "Máy đang chạy bằng pin. Hãy cắm sạc để tạo bản đồ 3D; việc này làm bộ xử lý làm việc nặng trong thời gian dài."
                    .to_owned()
            }
        },
        Blocker::NoMap => match lang {
            Lang::En => "Build the 2D map first.".to_owned(),
            Lang::Vi => "Hãy tạo bản đồ 2D trước.".to_owned(),
        },
        Blocker::ReadOnly => match lang {
            Lang::En => {
                "This map file is read-only, so a 3D map could not be saved."
                    .to_owned()
            }
            Lang::Vi => {
                "Tệp bản đồ này chỉ đọc, nên không lưu được bản đồ 3D."
                    .to_owned()
            }
        },
        Blocker::Busy => match lang {
            Lang::En => "A 3D build is already running.".to_owned(),
            Lang::Vi => "Một bản đồ 3D đang được tạo.".to_owned(),
        },
    }
}

fn unmeasured(lang: Lang, why: ProbeError) -> String {
    let what = match (lang, why) {
        (Lang::En, ProbeError::Cpus) => "its processors",
        (Lang::En, ProbeError::Memory) => "its memory",
        (Lang::En, ProbeError::Disk) => "its free disk space",
        (Lang::Vi, ProbeError::Cpus) => "bộ xử lý",
        (Lang::Vi, ProbeError::Memory) => "bộ nhớ",
        (Lang::Vi, ProbeError::Disk) => "ổ đĩa trống",
    };
    match lang {
        Lang::En => {
            format!("This PC could not be measured ({what}), so the 3D build is not offered.")
        }
        Lang::Vi => format!("Không đo được máy tính này ({what}), nên không cho tạo bản đồ 3D."),
    }
}

/// Bytes as gigabytes with one decimal, as the owner reads them on a disk or memory label.
fn gb(bytes: u64) -> String {
    format!("{:.1}", bytes as f64 / 1e9)
}

fn refusal(lang: Lang, why: Refusal) -> String {
    match (lang, why) {
        (Lang::En, Refusal::TooFewCpus { have, need }) => {
            format!("This PC has {have} processors; the 3D build needs {need}.")
        }
        (Lang::En, Refusal::TooLittleRam { have, need }) => {
            format!(
                "This PC has {} GB of memory; the 3D build needs {} GB.",
                gb(have),
                gb(need)
            )
        }
        (Lang::En, Refusal::TooLittleDisk { have, need }) => {
            format!(
                "This PC has {} GB of free disk space; the 3D build needs {} GB.",
                gb(have),
                gb(need)
            )
        }
        (Lang::Vi, Refusal::TooFewCpus { have, need }) => {
            format!("Máy tính này có {have} bộ xử lý; bản đồ 3D cần {need}.")
        }
        (Lang::Vi, Refusal::TooLittleRam { have, need }) => {
            format!(
                "Máy tính này có {} GB bộ nhớ; bản đồ 3D cần {} GB.",
                gb(have),
                gb(need)
            )
        }
        (Lang::Vi, Refusal::TooLittleDisk { have, need }) => {
            format!(
                "Máy tính này còn {} GB ổ đĩa trống; bản đồ 3D cần {} GB.",
                gb(have),
                gb(need)
            )
        }
    }
}

/// The failure line of a run that did not install a map: what happened, then that the 2D map
/// is as it was.
pub fn failure(error: &Build3dError) -> String {
    failure_in(current(), error)
}

/// Same as [`failure`], in a chosen language.
pub fn failure_in(lang: Lang, error: &Build3dError) -> String {
    let lead = t_in(lang, Word::FailedLead);
    let why = reason(lang, error);
    // The 2D map is back in memory in every case but this one, where it was edited meanwhile.
    if matches!(error, Build3dError::Unsaved) {
        return format!("{lead} {why}");
    }
    format!("{lead} {why} {}", t_in(lang, Word::Unchanged))
}

fn reason(lang: Lang, error: &Build3dError) -> &'static str {
    match lang {
        Lang::En => reason_en(error),
        Lang::Vi => reason_vi(error),
    }
}

fn reason_en(error: &Build3dError) -> &'static str {
    match error {
        Build3dError::Missing => "the 3D build tool is not installed with the app.",
        Build3dError::Start => "the 3D build tool could not start.",
        Build3dError::Timeout => "it took too long and was stopped.",
        Build3dError::Ended => {
            "the tool stopped without an answer. The PC may have run out of memory."
        }
        Build3dError::Protocol | Build3dError::VersionMismatch { .. } => {
            "the 3D build tool does not match this version of the app."
        }
        Build3dError::Failed(Some(FailReason::BadSite)) => {
            "the 2D map could not be read by the tool."
        }
        Build3dError::Failed(Some(FailReason::Timeout)) => "it took too long.",
        Build3dError::Failed(Some(FailReason::Io)) => "it could not write its working files.",
        Build3dError::Failed(Some(FailReason::BadRequest | FailReason::UnsupportedVersion)) => {
            "the 3D build tool does not match this version of the app."
        }
        Build3dError::Failed(None) => "it failed.",
        Build3dError::BadResult => "the result could not be read.",
        Build3dError::Site => "the 2D map file could not be read.",
        Build3dError::Stale => "the 2D map changed meanwhile, so the result was not used.",
        Build3dError::Install => "the 3D map could not be saved.",
        Build3dError::Unsaved => {
            "the 3D map could not be saved. You edited the map meanwhile, so the edited map stays and is saved with your next change."
        }
        Build3dError::Cancelled => "you stopped it. What is done is kept.",
        Build3dError::Busy => "another 3D build is already running.",
    }
}

fn reason_vi(error: &Build3dError) -> &'static str {
    match error {
        Build3dError::Missing => "công cụ tạo 3D không được cài cùng ứng dụng.",
        Build3dError::Start => "không khởi động được công cụ tạo 3D.",
        Build3dError::Timeout => "mất quá nhiều thời gian nên đã dừng.",
        Build3dError::Ended => "công cụ dừng mà không trả lời. Máy có thể đã hết bộ nhớ.",
        Build3dError::Protocol | Build3dError::VersionMismatch { .. } => {
            "công cụ tạo 3D không khớp với phiên bản ứng dụng này."
        }
        Build3dError::Failed(Some(FailReason::BadSite)) => "công cụ không đọc được bản đồ 2D.",
        Build3dError::Failed(Some(FailReason::Timeout)) => "mất quá nhiều thời gian.",
        Build3dError::Failed(Some(FailReason::Io)) => "không ghi được các tệp làm việc.",
        Build3dError::Failed(Some(FailReason::BadRequest | FailReason::UnsupportedVersion)) => {
            "công cụ tạo 3D không khớp với phiên bản ứng dụng này."
        }
        Build3dError::Failed(None) => "việc tạo bị lỗi.",
        Build3dError::BadResult => "không đọc được kết quả.",
        Build3dError::Site => "không đọc được tệp bản đồ 2D.",
        Build3dError::Stale => "bản đồ 2D đã đổi trong lúc đó, nên không dùng kết quả.",
        Build3dError::Install => "không lưu được bản đồ 3D.",
        Build3dError::Unsaved => {
            "không lưu được bản đồ 3D. Bạn đã sửa bản đồ trong lúc đó, nên bản đã sửa được giữ lại và lưu cùng thay đổi tiếp theo."
        }
        Build3dError::Cancelled => "bạn đã dừng. Phần đã làm được giữ lại.",
        Build3dError::Busy => "một bản đồ 3D khác đang được tạo.",
    }
}

#[cfg(test)]
mod tests;
