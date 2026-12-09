//! Clip export state: the range dialog, the running export and its result.
//!
//! The user picks a start and end on the playback day (`HH:MM:SS`) and a folder. A confirmed
//! export reopens playback for that range and remuxes the stream into one MP4 (no
//! re-encode); `composition/clip.rs` drives the media side and reports progress here. The
//! media layer writes `<name>.part` and renames it only on success, so a cancelled or failed
//! export never leaves a file under the final name. Pure: no I/O.

use std::path::{Path, PathBuf};
use std::time::Duration;

use camdeck_core::ids::DeviceId;

use crate::ui::settings::{DirRejected, accept_dir};

/// Longest clip, in seconds (10 minutes).
pub const MAX_CLIP_SECS: i64 = 600;
/// Seconds kept before and after an alarm in the default range.
pub const ALARM_PAD_SECS: i64 = 15;
/// Default length when the range starts at the playing position.
pub const DEFAULT_CLIP_SECS: i64 = 30;
const DAY_SECS: i64 = 86_400;

/// Why the dialog's input cannot start an export.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipInputError {
    /// A time is not `HH:MM:SS` (or `HH:MM`) within the day.
    BadTime,
    /// The end is not after the start.
    Order,
    /// Longer than [`MAX_CLIP_SECS`].
    TooLong,
    /// The folder is not usable.
    Folder(DirRejected),
}

/// Why an export ended without a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipFailure {
    /// The stream never played or carried no keyframe.
    NoVideo,
    DiskFull,
    Io,
}

/// The open range dialog. Times are text as typed, relative to `day_start_unix`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipDialog {
    pub device: DeviceId,
    pub day_start_unix: i64,
    pub from: String,
    pub to: String,
    pub dir: String,
    pub error: Option<ClipInputError>,
}

/// The export that runs now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipJob {
    pub seq: u64,
    pub device: DeviceId,
    pub from_unix: i64,
    pub to_unix: i64,
    /// Media time written so far.
    pub written: Duration,
}

impl ClipJob {
    pub fn total(&self) -> Duration {
        Duration::from_secs(u64::try_from(self.to_unix - self.from_unix).unwrap_or(0))
    }

    /// Progress in `0.0..=1.0`.
    pub fn fraction(&self) -> f32 {
        let total = self.total().as_secs_f32();
        if total <= 0.0 {
            return 0.0;
        }
        (self.written.as_secs_f32() / total).clamp(0.0, 1.0)
    }
}

/// Whether the playback of a device with `caps` can be saved as a clip. Bridge devices say
/// so with `controls.clip_export`; a LAN camera's own SD playback always can, because the
/// export only remuxes the stream the app already plays. A camera known to have no card
/// has nothing to play, so it cannot.
pub fn export_allowed(caps: &camdeck_core::caps::Capabilities, bridge: bool) -> bool {
    caps.controls.clip_export
        || (!bridge
            && caps
                .playback
                .is_some_and(|p| p.sd && p.sd_card != Some(false)))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClipMsg {
    /// Opens the dialog with a default range and folder.
    Open {
        device: DeviceId,
        day_start_unix: i64,
        from_unix: i64,
        to_unix: i64,
        dir: PathBuf,
    },
    Close,
    SetFrom(String),
    SetTo(String),
    SetDir(String),
    Confirm,
    /// Cancels the running export.
    Cancel,
    /// Media time written by export `u64`.
    Progress(u64, Duration),
    /// Export `u64` ended.
    Done(u64, Result<PathBuf, ClipFailure>),
    DismissSaved,
    /// Opens the folder of the saved clip and dismisses the notice.
    OpenSavedFolder,
}

/// What [`ClipState::update`] asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClipOut {
    Start {
        seq: u64,
        device: DeviceId,
        from_unix: i64,
        to_unix: i64,
        dir: PathBuf,
    },
    Cancel(u64),
    /// Save this folder as the last used one.
    RememberDir(PathBuf),
    Saved(PathBuf),
    Failed(ClipFailure),
    OpenFolder(PathBuf),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClipState {
    pub dialog: Option<ClipDialog>,
    pub job: Option<ClipJob>,
    /// The last saved clip, until dismissed.
    pub saved: Option<PathBuf>,
    seq: u64,
}

impl ClipState {
    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    pub fn update(&mut self, msg: ClipMsg) -> Vec<ClipOut> {
        match msg {
            ClipMsg::Open {
                device,
                day_start_unix,
                from_unix,
                to_unix,
                dir,
            } => {
                if self.job.is_none() {
                    self.dialog = Some(ClipDialog {
                        device,
                        day_start_unix,
                        from: format_hms(from_unix - day_start_unix),
                        to: format_hms(to_unix - day_start_unix),
                        dir: dir.display().to_string(),
                        error: None,
                    });
                }
                Vec::new()
            }
            ClipMsg::Close => {
                self.dialog = None;
                Vec::new()
            }
            ClipMsg::SetFrom(s) => self.edit(|d| d.from = s),
            ClipMsg::SetTo(s) => self.edit(|d| d.to = s),
            ClipMsg::SetDir(s) => self.edit(|d| d.dir = s),
            ClipMsg::Confirm => self.confirm(),
            ClipMsg::Cancel => match self.job.take() {
                Some(job) => vec![ClipOut::Cancel(job.seq)],
                None => Vec::new(),
            },
            ClipMsg::Progress(seq, written) => {
                if let Some(job) = self.job.as_mut().filter(|j| j.seq == seq) {
                    job.written = written.min(job.total());
                }
                Vec::new()
            }
            ClipMsg::Done(seq, result) => {
                if self.job.as_ref().is_none_or(|j| j.seq != seq) {
                    return Vec::new();
                }
                self.job = None;
                match result {
                    Ok(path) => {
                        self.saved = Some(path.clone());
                        vec![ClipOut::Saved(path)]
                    }
                    Err(f) => vec![ClipOut::Failed(f)],
                }
            }
            ClipMsg::DismissSaved => {
                self.saved = None;
                Vec::new()
            }
            ClipMsg::OpenSavedFolder => self
                .saved
                .take()
                .and_then(|p| p.parent().map(Path::to_path_buf))
                .map(ClipOut::OpenFolder)
                .into_iter()
                .collect(),
        }
    }

    fn edit(&mut self, f: impl FnOnce(&mut ClipDialog)) -> Vec<ClipOut> {
        if let Some(d) = self.dialog.as_mut() {
            f(d);
            d.error = None;
        }
        Vec::new()
    }

    fn confirm(&mut self) -> Vec<ClipOut> {
        let Some(d) = self.dialog.as_mut() else {
            return Vec::new();
        };
        if self.job.is_some() {
            return Vec::new();
        }
        let checked = validate(&d.from, &d.to, &d.dir);
        let (from, to, dir) = match checked {
            Ok(v) => v,
            Err(e) => {
                d.error = Some(e);
                return Vec::new();
            }
        };
        let d = self.dialog.take().unwrap_or_else(|| unreachable!());
        self.seq += 1;
        let (from_unix, to_unix) = (d.day_start_unix + from, d.day_start_unix + to);
        self.job = Some(ClipJob {
            seq: self.seq,
            device: d.device.clone(),
            from_unix,
            to_unix,
            written: Duration::ZERO,
        });
        self.saved = None;
        vec![
            ClipOut::RememberDir(dir.clone()),
            ClipOut::Start {
                seq: self.seq,
                device: d.device,
                from_unix,
                to_unix,
                dir,
            },
        ]
    }
}

/// Seconds into the day of the start and end, and the folder.
pub fn validate(from: &str, to: &str, dir: &str) -> Result<(i64, i64, PathBuf), ClipInputError> {
    let from = parse_hms(from).ok_or(ClipInputError::BadTime)?;
    let to = parse_hms(to).ok_or(ClipInputError::BadTime)?;
    if to <= from {
        return Err(ClipInputError::Order);
    }
    if to - from > MAX_CLIP_SECS {
        return Err(ClipInputError::TooLong);
    }
    let dir = accept_dir(Path::new(dir.trim())).map_err(ClipInputError::Folder)?;
    Ok((from, to, dir))
}

/// `HH:MM:SS` or `HH:MM` as seconds into the day, `0..=86400`.
pub fn parse_hms(s: &str) -> Option<i64> {
    let parts: Vec<&str> = s.trim().split(':').collect();
    if !(2..=3).contains(&parts.len()) {
        return None;
    }
    let mut n = [0i64; 3];
    for (slot, p) in n.iter_mut().zip(&parts) {
        if p.is_empty() || p.len() > 2 || !p.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        *slot = p.parse().ok()?;
    }
    let [h, m, sec] = n;
    if m > 59 || sec > 59 {
        return None;
    }
    let t = h * 3600 + m * 60 + sec;
    (t <= DAY_SECS).then_some(t)
}

pub fn format_hms(secs: i64) -> String {
    let s = secs.clamp(0, DAY_SECS);
    format!("{:02}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60)
}

/// The default range: the alarm ± [`ALARM_PAD_SECS`], else [`DEFAULT_CLIP_SECS`] from the
/// playing position, else the last `DEFAULT_CLIP_SECS` of the last segment. Clamped to the
/// day.
pub fn default_range(
    alarm_unix: Option<i64>,
    playing_from: Option<i64>,
    last_segment: Option<(i64, i64)>,
    day_start_unix: i64,
) -> (i64, i64) {
    let (a, b) = if let Some(t) = alarm_unix {
        (t - ALARM_PAD_SECS, t + ALARM_PAD_SECS)
    } else if let Some(t) = playing_from {
        (t, t + DEFAULT_CLIP_SECS)
    } else if let Some((s, e)) = last_segment {
        ((e - DEFAULT_CLIP_SECS).max(s), e)
    } else {
        (day_start_unix, day_start_unix + DEFAULT_CLIP_SECS)
    };
    let lo = day_start_unix;
    let hi = day_start_unix + DAY_SECS;
    (a.clamp(lo, hi), b.clamp(lo, hi))
}

/// The clip folder: the last used one if still accepted, else the Videos folder if
/// accepted, else `fallback`. A folder on the system drive is accepted (owner decision D1);
/// the dialog warns about it.
pub fn default_dir(last: Option<&Path>, videos: Option<&Path>, fallback: &Path) -> PathBuf {
    last.into_iter()
        .chain(videos)
        .find_map(|p| accept_dir(p).ok())
        .unwrap_or_else(|| fallback.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i64 = 1_700_000_000;

    fn dev() -> DeviceId {
        DeviceId::new("ezviz:a:CAM1")
    }

    fn open(st: &mut ClipState, from: i64, to: i64) {
        st.update(ClipMsg::Open {
            device: dev(),
            day_start_unix: DAY,
            from_unix: DAY + from,
            to_unix: DAY + to,
            dir: PathBuf::from(r"E:\Clips"),
        });
    }

    #[test]
    fn parses_times() {
        assert_eq!(parse_hms("01:02:03"), Some(3723));
        assert_eq!(parse_hms(" 7:05 "), Some(7 * 3600 + 300));
        assert_eq!(parse_hms("24:00:00"), Some(DAY_SECS));
        for bad in [
            "", "1", "24:00:01", "10:60", "a:b", "1:2:3:4", "100:00", "-1:00",
        ] {
            assert_eq!(parse_hms(bad), None, "{bad}");
        }
    }

    #[test]
    fn default_range_prefers_alarm_then_playing_then_last_segment() {
        assert_eq!(
            default_range(Some(DAY + 100), Some(DAY + 500), None, DAY),
            (DAY + 85, DAY + 115)
        );
        assert_eq!(
            default_range(None, Some(DAY + 500), None, DAY),
            (DAY + 500, DAY + 530)
        );
        assert_eq!(
            default_range(None, None, Some((DAY + 10, DAY + 20)), DAY),
            (DAY + 10, DAY + 20)
        );
        assert_eq!(
            default_range(Some(DAY + 5), None, None, DAY),
            (DAY, DAY + 20)
        );
    }

    #[test]
    fn default_dir_skips_rejected_folders() {
        let fb = Path::new(r"E:\Snaps");
        assert_eq!(
            default_dir(Some(Path::new(r"E:\Last")), None, fb),
            PathBuf::from(r"E:\Last")
        );
        // Drive C: is accepted now (UX-06).
        assert_eq!(
            default_dir(None, Some(Path::new(r"C:\Users\x\Videos")), fb),
            PathBuf::from(r"C:\Users\x\Videos")
        );
        assert_eq!(
            default_dir(Some(Path::new("rel")), Some(Path::new(r"D:\Videos")), fb),
            PathBuf::from(r"D:\Videos")
        );
    }

    #[test]
    fn confirm_starts_and_remembers_the_folder() {
        let mut st = ClipState::default();
        open(&mut st, 100, 130);
        assert_eq!(st.dialog.as_ref().unwrap().from, "00:01:40");
        let out = st.update(ClipMsg::Confirm);
        assert_eq!(
            out,
            vec![
                ClipOut::RememberDir(PathBuf::from(r"E:\Clips")),
                ClipOut::Start {
                    seq: 1,
                    device: dev(),
                    from_unix: DAY + 100,
                    to_unix: DAY + 130,
                    dir: PathBuf::from(r"E:\Clips"),
                },
            ]
        );
        assert!(st.dialog.is_none());
        assert!(st.busy());
        // A second dialog cannot open while one runs.
        open(&mut st, 0, 10);
        assert!(st.dialog.is_none());
    }

    #[test]
    fn rejects_bad_input_and_keeps_the_dialog() {
        let mut st = ClipState::default();
        open(&mut st, 100, 100 + MAX_CLIP_SECS + 1);
        assert!(st.update(ClipMsg::Confirm).is_empty());
        assert_eq!(
            st.dialog.as_ref().unwrap().error,
            Some(ClipInputError::TooLong)
        );
        st.update(ClipMsg::SetTo("00:01:00".into()));
        assert_eq!(st.dialog.as_ref().unwrap().error, None);
        st.update(ClipMsg::Confirm);
        assert_eq!(
            st.dialog.as_ref().unwrap().error,
            Some(ClipInputError::Order)
        );
        st.update(ClipMsg::SetTo("xx".into()));
        st.update(ClipMsg::Confirm);
        assert_eq!(
            st.dialog.as_ref().unwrap().error,
            Some(ClipInputError::BadTime)
        );
        st.update(ClipMsg::SetTo("00:02:00".into()));
        // Drive C: is accepted now (UX-06); a relative folder is still refused.
        st.update(ClipMsg::SetDir("Videos".into()));
        st.update(ClipMsg::Confirm);
        assert_eq!(
            st.dialog.as_ref().unwrap().error,
            Some(ClipInputError::Folder(DirRejected::NotAbsolute))
        );
        assert!(!st.busy());
    }

    #[test]
    fn exactly_ten_minutes_is_allowed() {
        assert!(validate("00:00:00", "00:10:00", r"E:\C").is_ok());
        assert_eq!(
            validate("00:00:00", "00:10:01", r"E:\C"),
            Err(ClipInputError::TooLong)
        );
    }

    #[test]
    fn progress_then_saved() {
        let mut st = ClipState::default();
        open(&mut st, 0, 30);
        st.update(ClipMsg::Confirm);
        st.update(ClipMsg::Progress(1, Duration::from_secs(15)));
        assert!((st.job.as_ref().unwrap().fraction() - 0.5).abs() < 1e-6);
        // Stale ids are ignored.
        st.update(ClipMsg::Progress(9, Duration::from_secs(29)));
        assert!(st.update(ClipMsg::Done(9, Ok("x".into()))).is_empty());
        let p = PathBuf::from(r"E:\Clips\a.mp4");
        assert_eq!(
            st.update(ClipMsg::Done(1, Ok(p.clone()))),
            vec![ClipOut::Saved(p.clone())]
        );
        assert_eq!(st.saved, Some(p));
        assert!(!st.busy());
        st.update(ClipMsg::DismissSaved);
        assert!(st.saved.is_none());
    }

    #[test]
    fn export_needs_the_flag_on_a_bridge_but_only_sd_on_a_lan_camera() {
        use camdeck_core::caps::{Capabilities, PlaybackCaps};
        let mut caps = Capabilities {
            playback: Some(PlaybackCaps {
                sd: true,
                cloud: false,
                sd_card: None,
            }),
            ..Capabilities::default()
        };
        assert!(!export_allowed(&caps, true));
        assert!(export_allowed(&caps, false));
        caps.controls.clip_export = true;
        assert!(export_allowed(&caps, true));
        let none = Capabilities::default();
        assert!(!export_allowed(&none, false));
        assert!(!export_allowed(&none, true));
    }

    #[test]
    fn export_is_off_for_a_lan_camera_known_to_have_no_card() {
        use camdeck_core::caps::{Capabilities, PlaybackCaps};
        let with_card = |sd_card: Option<bool>| Capabilities {
            playback: Some(PlaybackCaps {
                sd: true,
                cloud: false,
                sd_card,
            }),
            ..Capabilities::default()
        };
        assert!(!export_allowed(&with_card(Some(false)), false));
        assert!(export_allowed(&with_card(Some(true)), false));
        assert!(export_allowed(&with_card(None), false));
        let mut bridge = with_card(Some(false));
        bridge.controls.clip_export = true;
        assert!(export_allowed(&bridge, true));
    }

    #[test]
    fn open_saved_folder_opens_the_parent_once() {
        let mut st = ClipState {
            saved: Some(PathBuf::from(r"E:\Clips\a.mp4")),
            ..ClipState::default()
        };
        assert_eq!(
            st.update(ClipMsg::OpenSavedFolder),
            vec![ClipOut::OpenFolder(PathBuf::from(r"E:\Clips"))]
        );
        assert!(st.saved.is_none());
        assert!(st.update(ClipMsg::OpenSavedFolder).is_empty());
    }

    #[test]
    fn cancel_stops_and_ignores_the_late_result() {
        let mut st = ClipState::default();
        open(&mut st, 0, 30);
        st.update(ClipMsg::Confirm);
        assert_eq!(st.update(ClipMsg::Cancel), vec![ClipOut::Cancel(1)]);
        assert!(!st.busy());
        assert!(st.update(ClipMsg::Done(1, Ok("x".into()))).is_empty());
        assert!(st.saved.is_none());
        assert!(st.update(ClipMsg::Cancel).is_empty());
    }

    #[test]
    fn failure_is_reported() {
        let mut st = ClipState::default();
        open(&mut st, 0, 30);
        st.update(ClipMsg::Confirm);
        assert_eq!(
            st.update(ClipMsg::Done(1, Err(ClipFailure::DiskFull))),
            vec![ClipOut::Failed(ClipFailure::DiskFull)]
        );
        assert!(!st.busy());
    }
}
