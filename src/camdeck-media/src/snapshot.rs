//! Snapshot encoding and file naming.
//!
//! A snapshot tries the device first (ONVIF / bridge) and falls back to a JPEG encoded from
//! the latest decoded frame. Files are named `<camera>_YYYYMMDD_HHMMSS.jpg` in a folder the
//! caller chooses; a second snapshot in the same second gets `_2`, `_3`, ...

use std::future::Future;
use std::io::Write;
use std::path::{Path, PathBuf};

use camdeck_core::error::Error;
use camdeck_core::traits::Snapshot;

/// JPEG quality of the decoded-frame fallback.
pub const FALLBACK_QUALITY: u8 = 90;

/// Longest camera-name stem, in chars, so a hostile or huge name cannot push the path past
/// `MAX_PATH` or make the write fail.
const MAX_STEM_CHARS: usize = 80;

/// Names Windows reserves for devices, with or without an extension.
const RESERVED: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// `<sanitised camera>_YYYYMMDD_HHMMSS.jpg` for `at = (year, month, day, hour, min, sec)`.
/// See [`safe_name`] for the sanitising.
pub fn snapshot_file_name(camera: &str, at: (u16, u8, u8, u8, u8, u8)) -> String {
    let base = safe_name(camera);
    let (y, mo, d, h, mi, s) = at;
    format!("{base}_{y:04}{mo:02}{d:02}_{h:02}{mi:02}{s:02}.jpg")
}

/// A camera name made safe as a Windows file name stem. Unicode letters stay;
/// `\ / : * ? " < > |` and control characters go; trailing dots and spaces are trimmed; an
/// empty name becomes `camera`; a reserved name gets a `_` suffix; the stem is cut to
/// [`MAX_STEM_CHARS`] chars (before the reserved-name suffix).
pub fn safe_name(camera: &str) -> String {
    let cleaned: String = camera
        .chars()
        .filter(|c| {
            !c.is_control() && !matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
        })
        .take(MAX_STEM_CHARS)
        .collect();
    let mut base = cleaned
        .trim_start()
        .trim_end_matches(['.', ' '])
        .trim_end()
        .to_owned();
    if base.is_empty() {
        base = "camera".to_owned();
    }
    // Windows reserves `NUL` and `NUL.txt` alike, so the suffix goes right after the stem.
    let stem_len = base.find('.').unwrap_or(base.len());
    if RESERVED
        .iter()
        .any(|r| r.eq_ignore_ascii_case(base[..stem_len].trim_end()))
    {
        base.insert(stem_len, '_');
    }
    base
}

/// `dir/name`, or `dir/<stem>_2.<ext>`, `_3`, ... when that file already exists.
pub fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) => (s, Some(e)),
        None => (name, None),
    };
    (2u32..)
        .map(|n| match ext {
            Some(e) => dir.join(format!("{stem}_{n}.{e}")),
            None => dir.join(format!("{stem}_{n}")),
        })
        .find(|p| !p.exists())
        .unwrap_or(first)
}

/// The current local time as `(year, month, day, hour, min, sec)`; UTC only if the local
/// offset cannot be determined.
pub fn now_parts() -> (u16, u8, u8, u8, u8, u8) {
    let t = time::OffsetDateTime::now_local().unwrap_or_else(|_| time::OffsetDateTime::now_utc());
    (
        u16::try_from(t.year()).unwrap_or(0),
        u8::from(t.month()),
        t.day(),
        t.hour(),
        t.minute(),
        t.second(),
    )
}

/// A short, secret-free name for an error (never its `Display`, which may carry vendor text).
fn error_kind(e: &Error) -> &'static str {
    match e {
        Error::NotSupported { .. } => "not_supported",
        Error::Auth { .. } => "auth",
        Error::Offline { .. } => "offline",
        Error::Timeout => "timeout",
        Error::RateLimited { .. } => "rate_limited",
        Error::Vendor { .. } => "vendor",
        Error::Incompatible { .. } => "incompatible",
        Error::Protocol(_) => "protocol",
        Error::SecretStoreUnavailable(_) => "secret_store_unavailable",
        Error::Media(_) => "media",
        Error::Io(_) => "io",
        Error::Internal(_) => "internal",
    }
}

/// JPEG bytes: the device snapshot when there is one and it works, else `fallback()`.
/// A device failure logs one WARN (no URL, no secret, no vendor text).
pub async fn capture<F, Fut>(device: Option<&dyn Snapshot>, fallback: F) -> Result<Vec<u8>, Error>
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = Result<Vec<u8>, Error>>,
{
    if let Some(dev) = device {
        match dev.snapshot(None).await {
            Ok(img) if img.mime == "image/jpeg" && !img.bytes.is_empty() => return Ok(img.bytes),
            Ok(img) => {
                tracing::warn!(
                    mime = img.mime,
                    "device snapshot is not a JPEG; using the decoded frame"
                );
            }
            Err(e) => {
                tracing::warn!(
                    error = error_kind(&e),
                    "device snapshot failed; using the decoded frame"
                );
            }
        }
    }
    fallback().await
}

/// Writes `bytes` to a new file named for `camera` and the current time in `dir`.
pub async fn write_jpeg(dir: &Path, camera: &str, bytes: Vec<u8>) -> Result<PathBuf, Error> {
    let dir = dir.to_path_buf();
    let name = snapshot_file_name(camera, now_parts());
    tokio::task::spawn_blocking(move || write_new(&dir, &name, &bytes))
        .await
        .map_err(|e| Error::Internal(format!("snapshot write task failed: {e}")))?
}

fn write_new(dir: &Path, name: &str, bytes: &[u8]) -> Result<PathBuf, Error> {
    // `create_new` closes the race between two snapshots in the same second.
    for _ in 0..16 {
        let path = unique_path(dir, name);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut f) => {
                f.write_all(bytes)
                    .and_then(|()| f.sync_all())
                    .map_err(|e| Error::Io(e.kind().to_string()))?;
                return Ok(path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(Error::Io(e.kind().to_string())),
        }
    }
    Err(Error::Io("could not pick a free snapshot file name".into()))
}

#[cfg(test)]
mod tests {
    use camdeck_core::sync::lock;
    use std::sync::Arc;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use camdeck_core::traits::{BoxFuture, Image};
    use tracing::field::{Field, Visit};
    use tracing::span::{Attributes, Id, Record};
    use tracing::{Event, Level, Metadata, Subscriber};

    use super::*;

    /// `now_parts` is wall-clock local time (the offset is always known on Windows).
    #[test]
    fn now_parts_is_local_time() {
        let local = time::OffsetDateTime::now_local().expect("local offset");
        let (y, mo, d, h, mi, s) = now_parts();
        let parts = time::PrimitiveDateTime::new(
            time::Date::from_calendar_date(i32::from(y), time::Month::try_from(mo).unwrap(), d)
                .unwrap(),
            time::Time::from_hms(h, mi, s).unwrap(),
        );
        let local = time::PrimitiveDateTime::new(local.date(), local.time());
        assert!(
            (parts - local).abs() < time::Duration::seconds(2),
            "{parts} is not local time {local}"
        );
    }

    const AT: (u16, u8, u8, u8, u8, u8) = (2026, 11, 22, 9, 5, 7);

    #[test]
    fn snapshot_name_keeps_vietnamese_and_strips_reserved() {
        assert_eq!(
            snapshot_file_name("Cổng trước: A/B?", AT),
            "Cổng trước AB_20261122_090507.jpg"
        );
        assert_eq!(
            snapshot_file_name("a\\b*c\"d<e>f|g\u{7}h. . ", AT),
            "abcdefgh_20261122_090507.jpg"
        );
    }

    #[test]
    fn snapshot_name_dedups_same_second() {
        let dir = tempfile::tempdir().expect("tempdir");
        let name = snapshot_file_name("Cam", AT);
        let first = unique_path(dir.path(), &name);
        assert_eq!(first, dir.path().join("Cam_20261122_090507.jpg"));
        std::fs::write(&first, b"x").expect("write");
        let second = unique_path(dir.path(), &name);
        assert_eq!(second, dir.path().join("Cam_20261122_090507_2.jpg"));
        std::fs::write(&second, b"x").expect("write");
        assert_eq!(
            unique_path(dir.path(), &name),
            dir.path().join("Cam_20261122_090507_3.jpg")
        );
        let written = write_new(dir.path(), &name, b"jpeg").expect("write_new");
        assert_eq!(written, dir.path().join("Cam_20261122_090507_3.jpg"));
        assert_eq!(std::fs::read(written).expect("read"), b"jpeg");
    }

    #[test]
    fn long_camera_names_are_capped_on_a_char_boundary() {
        let long = "Cổng trước ".repeat(200);
        let stem = safe_name(&long);
        assert!(
            stem.chars().count() <= MAX_STEM_CHARS,
            "{} chars",
            stem.chars().count()
        );
        assert!(stem.starts_with("Cổng trước Cổng"));
        // A cut that lands on a space must not leave a trailing space (Windows strips it).
        let cut = format!("{} tail", "a".repeat(MAX_STEM_CHARS - 1));
        assert_eq!(safe_name(&cut), "a".repeat(MAX_STEM_CHARS - 1));
        let name = snapshot_file_name(&long, AT);
        assert!(name.ends_with("_20261122_090507.jpg"));
        assert!(name.chars().count() <= MAX_STEM_CHARS + "_20261122_090507.jpg".len());
    }

    #[test]
    fn snapshot_name_reserved_and_empty() {
        assert_eq!(snapshot_file_name("CON", AT), "CON__20261122_090507.jpg");
        assert_eq!(snapshot_file_name("com1", AT), "com1__20261122_090507.jpg");
        assert_eq!(
            snapshot_file_name("nul.txt", AT),
            "nul_.txt_20261122_090507.jpg"
        );
        assert_eq!(snapshot_file_name("???", AT), "camera_20261122_090507.jpg");
        assert_eq!(snapshot_file_name(" .. ", AT), "camera_20261122_090507.jpg");
        assert_eq!(
            snapshot_file_name("CONSOLE", AT),
            "CONSOLE_20261122_090507.jpg"
        );
    }

    /// Counts WARN events and keeps their rendered fields.
    #[derive(Default)]
    struct Capture {
        warns: AtomicUsize,
        text: Mutex<String>,
    }

    struct CaptureSub(Arc<Capture>);

    struct Text<'a>(&'a mut String);

    impl Visit for Text<'_> {
        fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
            self.0.push_str(&format!("{}={value:?} ", field.name()));
        }
    }

    impl Subscriber for CaptureSub {
        fn enabled(&self, _: &Metadata<'_>) -> bool {
            true
        }
        fn new_span(&self, _: &Attributes<'_>) -> Id {
            Id::from_u64(1)
        }
        fn record(&self, _: &Id, _: &Record<'_>) {}
        fn record_follows_from(&self, _: &Id, _: &Id) {}
        fn event(&self, e: &Event<'_>) {
            if *e.metadata().level() == Level::WARN {
                self.0.warns.fetch_add(1, Ordering::SeqCst);
                let mut t = lock(&self.0.text);
                e.record(&mut Text(&mut t));
            }
        }
        fn enter(&self, _: &Id) {}
        fn exit(&self, _: &Id) {}
    }

    struct FailingDevice;

    impl Snapshot for FailingDevice {
        fn snapshot(&self, _: Option<u32>) -> BoxFuture<'_, Result<Image, Error>> {
            Box::pin(async {
                Err(Error::Vendor {
                    code: "500".into(),
                    message: "rtsp://user:SENTINEL-7f3a9c-DO-NOT-LEAK@cam/".into(),
                })
            })
        }
    }

    struct GoodDevice;

    impl Snapshot for GoodDevice {
        fn snapshot(&self, _: Option<u32>) -> BoxFuture<'_, Result<Image, Error>> {
            Box::pin(async {
                Ok(Image {
                    mime: "image/jpeg",
                    bytes: b"device".to_vec(),
                })
            })
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn device_failure_falls_back_with_one_secret_free_warn() {
        let cap = Arc::new(Capture::default());
        let _guard = tracing::subscriber::set_default(CaptureSub(cap.clone()));
        let got = capture(Some(&FailingDevice), || async { Ok(b"frame".to_vec()) })
            .await
            .expect("fallback");
        assert_eq!(got, b"frame");
        assert_eq!(cap.warns.load(Ordering::SeqCst), 1);
        let text = cap.text.lock().expect("text").clone();
        assert!(!text.contains("SENTINEL"), "secret in log: {text}");
        assert!(!text.contains("rtsp://"), "URL in log: {text}");

        let got = capture(Some(&GoodDevice), || async {
            panic!("no fallback expected")
        })
        .await
        .expect("device");
        assert_eq!(got, b"device");
        let got = capture(None, || async { Ok(b"frame".to_vec()) })
            .await
            .expect("no device");
        assert_eq!(got, b"frame");
        assert_eq!(
            cap.warns.load(Ordering::SeqCst),
            1,
            "only the failure warns"
        );
    }
}
