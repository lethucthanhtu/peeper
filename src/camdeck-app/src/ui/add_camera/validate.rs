//! Inline checks of the camera form.
//!
//! They run on every frame while the user types and the answer is drawn as text next to the
//! field. `build_config` calls the same functions, so Continue and Save never disagree with what
//! a field already said.

use std::net::Ipv4Addr;

use eframe::egui::{self, RichText};

use super::{CameraForm, FormError};
use crate::ui::icons::{self, Icon};
use crate::ui::theme;

/// What is wrong with each field right now. `None` means the field is fine, or is empty and has
/// not been asked for yet.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct FieldIssues {
    pub name: Option<FormError>,
    pub host: Option<FormError>,
    pub rtsp_port: Option<FormError>,
    pub onvif_port: Option<FormError>,
}

impl FieldIssues {
    pub fn ports(&self) -> Option<&FormError> {
        self.rtsp_port.as_ref().or(self.onvif_port.as_ref())
    }
}

/// An address the camera can be reached at: not empty, nothing that changes the meaning of a URL,
/// and a number with dots must be a whole IPv4 address (`192.168.1` and `10.0.0.256` are typos).
pub(super) fn check_host(host: &str) -> Result<(), FormError> {
    let host = host.trim();
    if host.is_empty() {
        return Err(FormError::MissingHost);
    }
    if host.contains(['@', '/', '?', '#', '\\']) || host.contains(char::is_whitespace) {
        return Err(FormError::BadHost);
    }
    let only_digits_and_dots = host.chars().all(|c| c.is_ascii_digit() || c == '.');
    if only_digits_and_dots && host.parse::<Ipv4Addr>().is_err() {
        return Err(FormError::BadHost);
    }
    Ok(())
}

/// Empty means "use the default".
pub(super) fn check_port(s: &str) -> Result<Option<u16>, FormError> {
    let s = s.trim();
    if s.is_empty() {
        return Ok(None);
    }
    match s.parse::<u16>() {
        Ok(p) if p > 0 => Ok(Some(p)),
        _ => Err(FormError::BadPort),
    }
}

/// The issues of `form`. A field that is still empty is only reported once `asked` is set (the
/// user pressed Continue or Save), so the form does not start out covered in red. `need_name`
/// says whether the name is on screen and required.
pub(super) fn issues(form: &CameraForm, need_name: bool, asked: bool) -> FieldIssues {
    let host = match check_host(&form.host) {
        Err(FormError::MissingHost) if !asked => None,
        other => other.err(),
    };
    let name =
        (need_name && asked && form.name.trim().is_empty()).then_some(FormError::MissingName);
    FieldIssues {
        name,
        host,
        rtsp_port: check_port(&form.rtsp_port).err(),
        onvif_port: check_port(&form.onvif_port).err(),
    }
}

/// The words under a field: a warning icon and the reason, in the danger colour. Nothing when the
/// field is fine.
pub(super) fn show(ui: &mut egui::Ui, issue: Option<&FormError>) {
    let Some(issue) = issue else { return };
    let p = theme::palette();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = theme::space::XS;
        icons::glyph(ui, Icon::Warning, 12.0, p.danger);
        ui.label(
            RichText::new(issue.to_string())
                .font(theme::font(theme::text::CAPTION))
                .color(p.danger),
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form(host: &str) -> CameraForm {
        CameraForm {
            host: host.to_owned(),
            ..CameraForm::default()
        }
    }

    #[test]
    fn hosts_that_are_addresses_pass() {
        for ok in ["192.168.1.50", "cam-1.local", "  10.0.0.2 ", "camera"] {
            assert_eq!(check_host(ok), Ok(()), "{ok}");
        }
    }

    #[test]
    fn a_number_with_dots_must_be_a_whole_ipv4_address() {
        for bad in ["192.168.1", "10.0.0.256", "1.2.3.4.5", "12345", "192..1.1"] {
            assert_eq!(check_host(bad), Err(FormError::BadHost), "{bad}");
        }
    }

    #[test]
    fn urls_and_spaces_are_not_hosts() {
        for bad in [
            "rtsp://cam",
            "cam/stream",
            "user@cam",
            "cam name",
            "cam?x",
            "a#b",
            "a\\b",
        ] {
            assert_eq!(check_host(bad), Err(FormError::BadHost), "{bad}");
        }
    }

    #[test]
    fn an_empty_host_is_missing() {
        assert_eq!(check_host("   "), Err(FormError::MissingHost));
    }

    #[test]
    fn ports_are_one_to_65535_and_empty_is_the_default() {
        assert_eq!(check_port(""), Ok(None));
        assert_eq!(check_port(" 554 "), Ok(Some(554)));
        assert_eq!(check_port("65535"), Ok(Some(65535)));
        for bad in ["0", "65536", "-1", "80a", "http"] {
            assert_eq!(check_port(bad), Err(FormError::BadPort), "{bad}");
        }
    }

    #[test]
    fn an_empty_host_stays_quiet_until_asked() {
        let f = form("");
        assert_eq!(issues(&f, false, false).host, None);
        assert_eq!(issues(&f, false, true).host, Some(FormError::MissingHost));
    }

    #[test]
    fn a_bad_host_is_reported_while_typing() {
        assert_eq!(
            issues(&form("192.168.1"), false, false).host,
            Some(FormError::BadHost)
        );
    }

    #[test]
    fn the_name_is_only_asked_for_when_it_is_on_screen_and_asked() {
        let f = form("192.168.1.2");
        assert_eq!(issues(&f, true, false).name, None);
        assert_eq!(issues(&f, false, true).name, None);
        assert_eq!(issues(&f, true, true).name, Some(FormError::MissingName));
    }

    #[test]
    fn each_port_gets_its_own_issue() {
        let mut f = form("192.168.1.2");
        f.onvif_port = "99999".into();
        let i = issues(&f, false, false);
        assert_eq!(i.rtsp_port, None);
        assert_eq!(i.onvif_port, Some(FormError::BadPort));
        assert_eq!(i.ports(), Some(&FormError::BadPort));
    }

    #[test]
    fn a_form_without_issues_builds_a_config() {
        let mut f = form("192.168.1.2");
        f.name = "Porch".into();
        assert_eq!(issues(&f, true, true), FieldIssues::default());
    }
}
