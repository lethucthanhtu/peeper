//! Windows OS toast notifications for alarm events.

use std::path::Path;
use std::sync::Mutex;

static PENDING_ACTIVATIONS: Mutex<Vec<String>> = Mutex::new(Vec::new());
static WAKE_FN: Mutex<Option<Box<dyn Fn() + Send + Sync>>> = Mutex::new(None);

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

    let notifier = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from("CamDeck"))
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
