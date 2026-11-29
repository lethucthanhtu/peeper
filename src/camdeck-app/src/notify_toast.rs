//! Windows OS toast notifications for alarm events.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

static PENDING_ACTIVATIONS: Mutex<Vec<String>> = Mutex::new(Vec::new());
static WAKE_FN: Mutex<Option<Box<dyn Fn() + Send + Sync>>> = Mutex::new(None);

/// Maximum number of toast image files to keep.
const MAX_TOAST_IMAGES: usize = 50;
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

/// Saves a decoded alarm picture to the toast cache directory and returns the file path.
/// Also cleans up old files beyond the count/age limits.
///
/// Returns `None` if the image bytes are empty or saving fails.
pub fn save_toast_image(
    toast_cache_dir: &Path,
    alarm_id: &str,
    image: &camdeck_core::traits::Image,
) -> Option<PathBuf> {
    use std::fs;

    if image.bytes.is_empty() {
        return None;
    }

    // Create directory if needed
    if let Err(e) = fs::create_dir_all(toast_cache_dir) {
        tracing::warn!(error = %e, "failed to create toast cache dir");
        return None;
    }

    // Determine extension from MIME type
    let ext = match image.mime {
        "image/jpeg" => "jpg",
        "image/png" => "png",
        _ => "jpg", // default
    };

    let file_name = format!("{alarm_id}.{ext}");
    let file_path = toast_cache_dir.join(&file_name);

    // Write the image bytes
    if let Err(e) = fs::write(&file_path, &image.bytes) {
        tracing::warn!(error = %e, path = %file_path.display(), "failed to write toast image");
        return None;
    }

    // Cleanup old files (cap count + age)
    cleanup_toast_cache(toast_cache_dir);

    Some(file_path)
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

/// Escapes special XML characters for safe inclusion in toast XML.
fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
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
    if let Some(path) = picture_path {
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
        let path = PathBuf::from("E:\\data\\snapshot.jpg");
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
        assert!(xml.contains("<image src=\"E:\\data\\snapshot.jpg\"/>"));
    }
}
