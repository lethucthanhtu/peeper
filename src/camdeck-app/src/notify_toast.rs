//! Windows OS toast notifications for alarm events.

use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::Mutex;
use std::time::SystemTime;

static PENDING_ACTIVATIONS: Mutex<Vec<String>> = Mutex::new(Vec::new());
static WAKE_FN: Mutex<Option<Box<dyn Fn() + Send + Sync>>> = Mutex::new(None);

/// Maximum number of toast image files to keep.
const MAX_TOAST_IMAGES: usize = 300;
/// Maximum age of toast image files (7 days).
const MAX_TOAST_IMAGE_AGE: std::time::Duration = std::time::Duration::from_secs(7 * 24 * 60 * 60);

pub fn set_wake_fn(f: Box<dyn Fn() + Send + Sync>) {
    if let Ok(mut lock) = WAKE_FN.lock() {
        *lock = Some(f);
    }
}

fn record_activation(device_id_str: String) {
    if let Ok(mut lock) = PENDING_ACTIVATIONS.lock() {
        lock.push(device_id_str);
    }
    if let Ok(lock) = WAKE_FN.lock()
        && let Some(wake) = lock.as_ref()
    {
        wake();
    }
}

pub fn take_pending_activations() -> Vec<String> {
    if let Ok(mut lock) = PENDING_ACTIVATIONS.lock() {
        std::mem::take(&mut *lock)
    } else {
        Vec::new()
    }
}

/// Largest preview a toast shows without cropping (Windows hero/inline image box).
pub const PREVIEW_MAX_W: u32 = 364;
/// See [`PREVIEW_MAX_W`].
pub const PREVIEW_MAX_H: u32 = 180;

/// A frame picture for a toast, already inside the preview box. `Debug` shows the size
/// only, so a message carrying one never dumps pixels into a log.
#[derive(Clone, PartialEq, Eq)]
pub struct Preview(pub std::sync::Arc<image::RgbImage>);

impl std::fmt::Debug for Preview {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Preview({}x{})", self.0.width(), self.0.height())
    }
}

/// Size that fits `w`x`h` inside the preview box, keeping the aspect ratio and never
/// scaling up.
fn fit_preview(w: u32, h: u32) -> (u32, u32) {
    if w <= PREVIEW_MAX_W && h <= PREVIEW_MAX_H {
        return (w.max(1), h.max(1));
    }
    let scale = (PREVIEW_MAX_W as f64 / w as f64).min(PREVIEW_MAX_H as f64 / h as f64);
    (
        ((w as f64 * scale).round() as u32).clamp(1, PREVIEW_MAX_W),
        ((h as f64 * scale).round() as u32).clamp(1, PREVIEW_MAX_H),
    )
}

/// A small RGB copy of a BGRA frame (nearest-neighbour), already inside the preview box.
/// Cheap enough to run on the detection worker for every frame that has a hit.
/// Returns `None` for an empty or short buffer.
pub fn bgra_preview(
    data: &[u8],
    width: u32,
    height: u32,
    stride: usize,
) -> Option<image::RgbImage> {
    if width == 0 || height == 0 || stride < width as usize * 4 {
        return None;
    }
    if data.len() < stride * (height as usize - 1) + width as usize * 4 {
        return None;
    }
    let (tw, th) = fit_preview(width, height);
    let mut out = image::RgbImage::new(tw, th);
    for y in 0..th {
        let sy = (y as u64 * height as u64 / th as u64) as usize;
        let row = &data[sy * stride..];
        for x in 0..tw {
            let sx = (x as u64 * width as u64 / tw as u64) as usize * 4;
            out.put_pixel(x, y, image::Rgb([row[sx + 2], row[sx + 1], row[sx]]));
        }
    }
    Some(out)
}

/// The cache file for `alarm_id`: a hash of the id, so ids (which can carry device
/// serials) never reach the file system.
pub fn preview_path(toast_cache_dir: &Path, alarm_id: &str) -> PathBuf {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(alarm_id.as_bytes());
    let name: String = digest[..8].iter().map(|b| format!("{b:02x}")).collect();
    toast_cache_dir.join(format!("{name}.jpg"))
}

/// Downscales `picture` into the preview box, writes it as JPEG into the toast cache and
/// prunes the cache. Returns the local file path, or `None` when writing fails.
pub fn save_toast_preview(
    toast_cache_dir: &Path,
    alarm_id: &str,
    picture: &image::RgbImage,
) -> Option<PathBuf> {
    if picture.width() == 0 || picture.height() == 0 {
        return None;
    }
    let (tw, th) = fit_preview(picture.width(), picture.height());
    let small;
    let picture = if (tw, th) == picture.dimensions() {
        picture
    } else {
        small = image::imageops::resize(picture, tw, th, image::imageops::FilterType::Triangle);
        &small
    };
    if let Err(e) = std::fs::create_dir_all(toast_cache_dir) {
        tracing::warn!(error = %e, "failed to create toast cache dir");
        return None;
    }
    let path = preview_path(toast_cache_dir, alarm_id);
    let mut bytes = Vec::new();
    let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 80);
    if let Err(e) = picture.write_with_encoder(encoder) {
        tracing::warn!(error = %e, "failed to encode toast preview");
        return None;
    }
    if let Err(e) = std::fs::write(&path, &bytes) {
        tracing::warn!(error = %e, "failed to write toast preview");
        return None;
    }
    cleanup_toast_cache(toast_cache_dir);
    Some(path)
}

/// The longest side an alarm picture may claim. A 4K or wide two-lens camera frame fits;
/// [`MAX_PICTURE_ALLOC`] bounds the memory either way.
const MAX_PICTURE_SIDE: u32 = 8192;
/// The most memory the decoder may use for one alarm picture.
const MAX_PICTURE_ALLOC: u64 = 64 * 1024 * 1024;

/// Decodes bridge-supplied picture bytes with size limits, so a tiny file that claims a huge
/// image cannot make the app allocate gigabytes.
fn decode_limited(bytes: &[u8]) -> image::ImageResult<image::DynamicImage> {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_PICTURE_SIDE);
    limits.max_image_height = Some(MAX_PICTURE_SIDE);
    limits.max_alloc = Some(MAX_PICTURE_ALLOC);
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()?;
    reader.limits(limits);
    reader.decode()
}

/// Decodes an alarm picture (JPEG or PNG bytes) and saves it like
/// [`save_toast_preview`]. Returns `None` for empty or undecodable bytes, so the
/// caller falls back to the text toast.
pub fn save_toast_image(
    toast_cache_dir: &Path,
    alarm_id: &str,
    image: &camdeck_core::traits::Image,
) -> Option<PathBuf> {
    if image.bytes.is_empty() {
        return None;
    }
    let decoded = match decode_limited(&image.bytes) {
        Ok(img) => img.to_rgb8(),
        Err(e) => {
            tracing::debug!(error = %e, "alarm picture did not decode; text toast");
            return None;
        }
    };
    save_toast_preview(toast_cache_dir, alarm_id, &decoded)
}

/// Cleans up the toast cache: removes files beyond MAX_TOAST_IMAGES (oldest first)
/// and files older than MAX_TOAST_IMAGE_AGE.
fn cleanup_toast_cache(toast_cache_dir: &Path) {
    use std::fs;

    let Ok(entries) = fs::read_dir(toast_cache_dir) else {
        return;
    };

    let mut files: Vec<_> = entries
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let path = e.path();
            let metadata = e.metadata().ok()?;
            let modified = metadata.modified().ok()?;
            Some((path, modified))
        })
        .collect();

    if files.is_empty() {
        return;
    }

    // Sort by modification time, oldest first
    files.sort_by_key(|(_, m)| *m);

    let now = SystemTime::now();

    // Remove files older than max age
    for (path, modified) in &files {
        if now.duration_since(*modified).unwrap_or_default() > MAX_TOAST_IMAGE_AGE {
            let _ = fs::remove_file(path);
        }
    }

    // Re-read remaining files
    let Ok(entries) = fs::read_dir(toast_cache_dir) else {
        return;
    };
    let mut files: Vec<_> = entries
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let path = e.path();
            let metadata = e.metadata().ok()?;
            let modified = metadata.modified().ok()?;
            Some((path, modified))
        })
        .collect();
    files.sort_by_key(|(_, m)| *m);

    // Remove excess files beyond count cap
    if files.len() > MAX_TOAST_IMAGES {
        let to_remove = files.len() - MAX_TOAST_IMAGES;
        for (path, _) in files.into_iter().take(to_remove) {
            let _ = fs::remove_file(path);
        }
    }
}

/// Reads the notification last-seen marker: unix seconds written by
/// [`keep_seen_marker`]. `None` when the file is missing or unreadable.
pub fn read_seen_marker(path: &Path) -> Option<SystemTime> {
    let text = std::fs::read_to_string(path).ok()?;
    let secs: u64 = text.trim().parse().ok()?;
    Some(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(secs))
}

/// Writes `at` as the notification last-seen marker.
pub fn write_seen_marker(path: &Path, at: SystemTime) -> std::io::Result<()> {
    let secs = at
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // Write beside the target, then rename over it: a crash mid-write never leaves a
    // torn marker behind.
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, secs.to_string())?;
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// Prunes the toast cache once at start-up, so files left by an older naming scheme
/// (`{alarm_id}.jpg`) go by age and count without waiting for the next preview write.
pub fn prune_toast_cache_at_startup(toast_cache_dir: &Path) {
    cleanup_toast_cache(toast_cache_dir);
}

/// Rewrites the last-seen marker now and every `period` while Peeper runs, so after a
/// close it tells roughly when Peeper last ran. Read it before starting this.
pub async fn keep_seen_marker(path: PathBuf, period: std::time::Duration) {
    let mut interval = tokio::time::interval(period);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut warned = false;
    loop {
        interval.tick().await;
        if let Err(e) = write_seen_marker(&path, SystemTime::now())
            && !warned
        {
            warned = true;
            tracing::warn!(error = %e, "could not write the notification last-seen marker");
        }
    }
}

/// Prefix of the launch string of a per-event toast.
const EVENT_LAUNCH_PREFIX: &str = "peeper:event:";

/// Longest id (before encoding) a per-event launch string carries.
const MAX_LAUNCH_ID: usize = 200;

/// Percent-encodes everything but letters, digits and `-_.:`, so `|` and `%` are unambiguous.
fn encode_id(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':') {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Strict inverse of [`encode_id`]: a stray `%`, a bad escape or non-UTF-8 bytes give `None`.
fn decode_id(s: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(s.len());
    let mut it = s.bytes();
    while let Some(b) = it.next() {
        if b == b'%' {
            let hex = [it.next()?, it.next()?];
            let v = u8::from_str_radix(std::str::from_utf8(&hex).ok()?, 16).ok()?;
            bytes.push(v);
        } else if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':') {
            bytes.push(b);
        } else {
            return None;
        }
    }
    String::from_utf8(bytes).ok()
}

/// The launch string of a per-event toast: names the camera and the alarm, so a click can open
/// that event rather than just the camera. An id too long to carry gives the bare camera id.
pub fn event_launch(device: &str, alarm: &str) -> String {
    if device.is_empty()
        || alarm.is_empty()
        || device.len() > MAX_LAUNCH_ID
        || alarm.len() > MAX_LAUNCH_ID
    {
        return device.to_owned();
    }
    format!(
        "{EVENT_LAUNCH_PREFIX}{}|{}",
        encode_id(device),
        encode_id(alarm)
    )
}

/// The `(device, alarm)` a per-event launch string names. `None` for anything else (a bare
/// camera id, an action, a malformed, empty or oversized part); the caller still checks both
/// ids exist.
pub fn parse_event_launch(launch: &str) -> Option<(String, String)> {
    let (device, alarm) = launch.strip_prefix(EVENT_LAUNCH_PREFIX)?.split_once('|')?;
    let (device, alarm) = (decode_id(device)?, decode_id(alarm)?);
    let sane =
        |s: &str| !s.is_empty() && s.len() <= MAX_LAUNCH_ID && !s.chars().any(char::is_control);
    (sane(&device) && sane(&alarm)).then_some((device, alarm))
}
/// Escapes special XML characters for safe inclusion in toast XML.
fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// Whether `path` is an absolute path on a local drive (`C:\...` or `\\?\C:\...`).
/// UNC shares (`\\srv\s`, `\\?\UNC\...`, `//srv/s`) and URLs are not local: the shell
/// would fetch them over the network.
fn is_local_file(path: &Path) -> bool {
    let on_a_drive = matches!(
        path.components().next(),
        Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
    );
    on_a_drive && path.is_absolute() && !path.to_string_lossy().contains("://")
}

/// Builds the toast notification XML payload.
///
/// This is a pure function that generates the standard ToastGeneric XML payload without
/// making any WinRT API calls, enabling easy unit testing.
pub fn toast_xml(
    camera: &str,
    kind_label: &str,
    time_label: &str,
    picture_path: Option<&Path>,
) -> String {
    toast_xml_with_launch(camera, kind_label, time_label, picture_path, "")
}

/// Builds the toast notification XML payload with a launch activation string.
pub fn toast_xml_with_launch(
    camera: &str,
    kind_label: &str,
    time_label: &str,
    picture_path: Option<&Path>,
    launch: &str,
) -> String {
    let mut xml = String::from("<toast");
    if !launch.is_empty() {
        xml.push_str(&format!(" launch=\"{}\"", xml_escape(launch)));
    }
    xml.push_str("><visual><binding template=\"ToastGeneric\">");
    xml.push_str(&format!("<text>{}</text>", xml_escape(camera)));
    xml.push_str(&format!("<text>{}</text>", xml_escape(kind_label)));
    if !time_label.is_empty() {
        xml.push_str(&format!("<text>{}</text>", xml_escape(time_label)));
    }
    // Only a local absolute file path goes into the toast; never a URL.
    if let Some(path) = picture_path.filter(|p| is_local_file(p)) {
        xml.push_str(&format!(
            "<image src=\"{}\"/>",
            xml_escape(&path.to_string_lossy())
        ));
    }
    xml.push_str("</binding></visual></toast>");
    xml
}

#[cfg(windows)]
pub fn show_toast(xml: &str, launch_device_id: Option<&str>) -> Result<(), String> {
    use windows::Data::Xml::Dom::XmlDocument;
    use windows::Foundation::TypedEventHandler;
    use windows::UI::Notifications::{
        ToastActivatedEventArgs, ToastNotification, ToastNotificationManager,
    };
    use windows::core::{HSTRING, Interface};

    let doc = XmlDocument::new().map_err(|e| format!("XmlDocument::new failed: {e}"))?;
    doc.LoadXml(&HSTRING::from(xml))
        .map_err(|e| format!("LoadXml failed: {e}"))?;

    let notification = ToastNotification::CreateToastNotification(&doc)
        .map_err(|e| format!("CreateToastNotification failed: {e}"))?;

    // Wire click-activation callback
    let fallback_launch = launch_device_id.map(|s| s.to_owned());
    let handler = TypedEventHandler::new(
        move |_sender, args: windows::core::Ref<'_, windows::core::IInspectable>| {
            let mut arg_str = String::new();
            if let Some(args_inspectable) = args.as_ref()
                && let Ok(activated_args) = args_inspectable.cast::<ToastActivatedEventArgs>()
                && let Ok(arguments) = activated_args.Arguments()
            {
                arg_str = arguments.to_string();
            }
            if arg_str.is_empty()
                && let Some(fb) = &fallback_launch
            {
                arg_str = fb.clone();
            }
            if !arg_str.is_empty() {
                record_activation(arg_str);
            }
            Ok(())
        },
    );
    let _ = notification.Activated(&handler);

    // Focus Assist note:
    // WinRT's ToastNotificationManager natively respects Windows Focus Assist / Quiet Hours
    // when using normal-priority toasts (the default). If Focus Assist is active,
    // the toast is silently routed to the Action Center without showing a popup.

    let notifier = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(
        crate::brand::APP_USER_MODEL_ID,
    ))
    .map_err(|e| format!("CreateToastNotifierWithId failed: {e}"))?;
    notifier
        .Show(&notification)
        .map_err(|e| format!("ToastNotifier::Show failed: {e}"))?;

    Ok(())
}

#[cfg(not(windows))]
pub fn show_toast(_xml: &str, _launch_device_id: Option<&str>) -> Result<(), String> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn an_event_launch_round_trips_and_rejects_hostile_strings() {
        let l = event_launch("cam-1", "al-9");
        assert_eq!(
            parse_event_launch(&l),
            Some(("cam-1".to_owned(), "al-9".to_owned()))
        );
        // Ids with the separator, the escape character and colons survive the round trip.
        for (d, a) in [
            ("bridge:ez|cam", "a|b%41:c"),
            ("cam 1", "%"),
            ("kamera-\u{e9}", "x:y"),
        ] {
            let l = event_launch(d, a);
            assert!(!l[EVENT_LAUNCH_PREFIX.len()..].replace('|', "").is_empty());
            assert_eq!(
                parse_event_launch(&l),
                Some((d.to_owned(), a.to_owned())),
                "{l}"
            );
        }
        // Too long to carry: only the camera.
        assert_eq!(event_launch("cam-1", &"x".repeat(500)), "cam-1");
        for bad in [
            "cam-1",
            "peeper:event:",
            "peeper:event:cam-1",
            "peeper:event:|al",
            "peeper:event:cam|",
            "peeper:event:a|b|c",
            "peeper:event:a%zz|b",
            "peeper:event:a%4|b",
            "peeper:event:a b|c",
            "peeper:event:a|b\u{0}",
            "view.notifications",
        ] {
            assert_eq!(parse_event_launch(bad), None, "{bad:?}");
        }
    }
    #[test]
    fn test_toast_xml_structure() {
        let xml = toast_xml("Front Yard", "Motion detected", "just now", None);
        assert!(xml.starts_with("<toast><visual><binding template=\"ToastGeneric\">"));
        assert!(xml.contains("<text>Front Yard</text>"));
        assert!(xml.contains("<text>Motion detected</text>"));
        assert!(xml.contains("<text>just now</text>"));
        assert!(!xml.contains("<image"));
        assert!(xml.ends_with("</binding></visual></toast>"));
    }

    #[test]
    fn test_toast_xml_with_picture_and_launch() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("snapshot.jpg");
        let xml = toast_xml_with_launch(
            "Gate & Alley",
            "Person <100%>",
            "2m ago",
            Some(&path),
            "bridge:ezviz:cam1",
        );
        assert!(xml.contains("launch=\"bridge:ezviz:cam1\""));
        assert!(xml.contains("<text>Gate &amp; Alley</text>"));
        assert!(xml.contains("<text>Person &lt;100%&gt;</text>"));
        assert!(xml.contains(&format!("<image src=\"{}\"/>", path.display())));
    }

    fn jpeg_bytes(w: u32, h: u32) -> Vec<u8> {
        let img = image::RgbImage::from_pixel(w, h, image::Rgb([200, 40, 40]));
        let mut out = Vec::new();
        img.write_with_encoder(image::codecs::jpeg::JpegEncoder::new(&mut out))
            .unwrap();
        out
    }

    fn picture(bytes: Vec<u8>) -> camdeck_core::traits::Image {
        camdeck_core::traits::Image {
            mime: "image/jpeg",
            bytes,
        }
    }

    #[test]
    fn a_url_never_reaches_the_toast() {
        for url in [
            "https://cloud.example/pic.jpg",
            "http://10.0.0.2/a.jpg",
            "https://x/a.jpg",
            "relative/pic.jpg",
            r"\\srv\s\a.jpg",
            r"\\?\UNC\srv\s\a.jpg",
            "//srv/s/a.jpg",
        ] {
            let xml = toast_xml("Cam", "Motion", "", Some(Path::new(url)));
            assert!(!xml.contains("<image"), "{url} must not be used: {xml}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_local_drive_path_reaches_the_toast() {
        for local in [r"C:\Users\a\toast-cache\a.jpg", r"\\?\C:\Users\a\a.jpg"] {
            let xml = toast_xml("Cam", "Motion", "", Some(Path::new(local)));
            assert!(xml.contains("<image"), "{local} must be used: {xml}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_drive_relative_or_url_in_a_drive_path_is_refused() {
        // `C:a.jpg` has a drive but is not absolute; a `://` anywhere is refused.
        for bad in [r"C:a.jpg", r"C:\x\https://h/a.jpg"] {
            let xml = toast_xml("Cam", "Motion", "", Some(Path::new(bad)));
            assert!(!xml.contains("<image"), "{bad} must not be used: {xml}");
        }
    }

    #[test]
    fn the_preview_is_a_small_local_jpeg_inside_the_cache_folder() {
        let home = tempfile::tempdir().unwrap();
        let cache = home.path().join("toast-cache");
        let id = "ezviz-SERIAL123-alarm-9";
        let path = save_toast_image(&cache, id, &picture(jpeg_bytes(1920, 1080))).unwrap();
        assert!(path.is_absolute());
        assert_eq!(path.parent(), Some(cache.as_path()));
        assert_eq!(path.extension().and_then(|e| e.to_str()), Some("jpg"));
        assert!(
            !path.to_string_lossy().contains("SERIAL123"),
            "the alarm id must not show in the file name"
        );
        let saved = image::open(&path).unwrap();
        assert_eq!((saved.width(), saved.height()), (320, 180));
        let xml = toast_xml("Cam", "Motion", "", Some(&path));
        assert!(xml.contains(&format!("<image src=\"{}\"/>", path.display())));
    }

    #[test]
    fn a_picture_with_oversized_dimensions_is_refused() {
        let home = tempfile::tempdir().unwrap();
        let cache = home.path().join("toast-cache");
        let png = |w: u32, h: u32| {
            let img = image::GrayImage::new(w, h);
            let mut out = Vec::new();
            img.write_with_encoder(image::codecs::png::PngEncoder::new(&mut out))
                .unwrap();
            out
        };
        // The limit is 8192 on each side: a wider or taller picture is dropped, the edge passes.
        for (w, h) in [(8193, 8), (8, 8193)] {
            assert_eq!(
                save_toast_image(&cache, "big", &picture(png(w, h))),
                None,
                "{w}x{h}"
            );
        }
        assert!(save_toast_image(&cache, "edge", &picture(png(8192, 8))).is_some());
    }

    #[test]
    fn real_camera_alarm_picture_sizes_fit_the_limits() {
        let home = tempfile::tempdir().unwrap();
        let cache = home.path().join("toast-cache");
        // 4K, and a wide two-lens or panoramic frame that is over 4096 on one side.
        for (i, (w, h)) in [(3840, 2160), (5120, 1440)].into_iter().enumerate() {
            let img = image::RgbImage::new(w, h);
            let mut out = Vec::new();
            img.write_with_encoder(image::codecs::jpeg::JpegEncoder::new(&mut out))
                .unwrap();
            assert!(
                save_toast_image(&cache, &format!("cam{i}"), &picture(out)).is_some(),
                "{w}x{h}"
            );
        }
    }

    #[test]
    fn no_or_broken_picture_falls_back_to_the_text_toast() {
        let home = tempfile::tempdir().unwrap();
        let cache = home.path().join("toast-cache");
        assert_eq!(save_toast_image(&cache, "a", &picture(Vec::new())), None);
        assert_eq!(
            save_toast_image(&cache, "a", &picture(b"not a jpeg".to_vec())),
            None
        );
        assert!(!cache.exists() || std::fs::read_dir(&cache).unwrap().count() == 0);
        assert_eq!(bgra_preview(&[], 0, 0, 0), None);
        assert_eq!(bgra_preview(&[0; 16], 4, 4, 16), None, "short buffer");
    }

    #[test]
    fn bgra_frames_shrink_into_the_preview_box_as_rgb() {
        let (w, h) = (1280u32, 720u32);
        let stride = w as usize * 4 + 64;
        let mut data = vec![0u8; stride * h as usize];
        for px in data.as_chunks_mut::<4>().0 {
            *px = [10, 20, 30, 255]; // B, G, R, A
        }
        let preview = bgra_preview(&data, w, h, stride).unwrap();
        assert_eq!(preview.dimensions(), (320, 180));
        assert_eq!(preview.get_pixel(5, 5).0, [30, 20, 10]);
        let small = bgra_preview(&[1, 2, 3, 4], 1, 1, 4).unwrap();
        assert_eq!(small.dimensions(), (1, 1), "never scaled up");
    }

    #[test]
    fn the_seen_marker_round_trips_in_whole_seconds() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("notify-seen");
        assert_eq!(read_seen_marker(&path), None, "no marker on the first run");
        let at = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_765_000_000);
        write_seen_marker(&path, at).unwrap();
        assert_eq!(read_seen_marker(&path), Some(at));
        assert!(
            !path.with_extension("tmp").exists(),
            "the temp file is renamed away"
        );
        let later = at + std::time::Duration::from_secs(10);
        write_seen_marker(&path, later).unwrap();
        assert_eq!(
            read_seen_marker(&path),
            Some(later),
            "overwrites the old marker"
        );
        assert!(!path.with_extension("tmp").exists());
        std::fs::write(&path, "garbage").unwrap();
        assert_eq!(read_seen_marker(&path), None);
    }

    fn set_mtime(path: &Path, at: SystemTime) {
        std::fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(at)
            .unwrap();
    }

    #[test]
    fn legacy_cache_files_are_pruned_at_startup_without_a_new_preview() {
        use std::time::Duration;
        let home = tempfile::tempdir().unwrap();
        let cache = home.path().join("toast-cache");
        std::fs::create_dir_all(&cache).unwrap();
        let legacy = cache.join("ezviz-SERIAL123-alarm-9.jpg");
        std::fs::write(&legacy, b"x").unwrap();
        set_mtime(
            &legacy,
            SystemTime::now() - Duration::from_secs(8 * 24 * 3600),
        );
        let fresh = cache.join("ezviz-SERIAL123-alarm-10.jpg");
        std::fs::write(&fresh, b"x").unwrap();
        prune_toast_cache_at_startup(&cache);
        assert!(!legacy.exists(), "an old legacy file goes at start-up");
        assert!(fresh.exists(), "a recent file stays");
        prune_toast_cache_at_startup(&home.path().join("missing"));
    }

    #[test]
    fn the_cache_is_pruned_by_count_and_age() {
        use std::time::Duration;
        let home = tempfile::tempdir().unwrap();
        let cache = home.path().join("toast-cache");
        std::fs::create_dir_all(&cache).unwrap();
        let stale = cache.join("stale.jpg");
        std::fs::write(&stale, b"x").unwrap();
        set_mtime(
            &stale,
            SystemTime::now() - Duration::from_secs(8 * 24 * 3600),
        );
        let img = image::RgbImage::from_pixel(8, 8, image::Rgb([1, 2, 3]));
        let base = SystemTime::now() - Duration::from_secs(3600);
        let mut last = PathBuf::new();
        for i in 0..(MAX_TOAST_IMAGES + 5) {
            last = save_toast_preview(&cache, &format!("alarm-{i}"), &img).unwrap();
            // Spread the times so "oldest first" is well defined.
            set_mtime(&last, base + Duration::from_secs(i as u64));
        }
        let left = std::fs::read_dir(&cache).unwrap().count();
        assert!(!stale.exists(), "files older than 7 days go");
        assert!(left <= MAX_TOAST_IMAGES, "{left} files left");
        assert!(last.exists(), "the newest preview stays");
        assert!(
            !preview_path(&cache, "alarm-0").exists(),
            "the oldest goes first"
        );
    }
}
