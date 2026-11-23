//! Owner: T21. UI: tile.
//!
//! One tile: the latest frame (or the device name while there is none), the Vietnamese
//! state text, the F3 debug overlay, a Retry button, and the session-password field.

use eframe::egui;

use camdeck_core::caps::Capabilities;
use camdeck_core::ids::DeviceId;
use camdeck_core::secret::SecretString;
use camdeck_media::path::{DecodePath, TileView};
use camdeck_media::session::{Hint, StateKind};

use crate::i18n;
use crate::state::Msg;

const BG: egui::Color32 = egui::Color32::from_gray(24);
const RETRY: &str = "Thử lại";
const PASSWORD_HINT: &str = "Nhập mật khẩu cho phiên này";
const SUBMIT: &str = "Xác nhận";
/// Shown when the camera's capability probe could not tell whether it has PTZ.
pub const PTZ_PROBE_FAILED: &str = "Không dò được PTZ";

/// What the grid knows about one tile this frame.
pub struct TileInput<'a> {
    pub id: &'a DeviceId,
    pub name: &'a str,
    pub view: Option<&'a TileView>,
    /// Texture and the size of the last uploaded frame.
    pub texture: Option<(egui::TextureId, (u32, u32))>,
    pub caps: Option<&'a Capabilities>,
    pub debug: bool,
    /// The last capability probe failed before it could detect PTZ.
    pub ptz_probe_failed: bool,
    /// The PTZ controls drive the matching cloud device, not the camera's own ONVIF PTZ.
    pub ptz_via_cloud: bool,
}

/// The PTZ hint of a tile, if any.
pub fn ptz_hint(input: &TileInput<'_>) -> Option<&'static str> {
    if input.ptz_via_cloud {
        return Some(crate::i18n::ptz_via_cloud());
    }
    input.ptz_probe_failed.then_some(PTZ_PROBE_FAILED)
}

/// States in which the tile offers a Retry button.
pub fn needs_retry(state: StateKind) -> bool {
    matches!(
        state,
        StateKind::AuthFailed | StateKind::SecretStoreUnavailable | StateKind::ProviderUnavailable
    )
}

/// The tile asks for a password for this session only.
pub fn needs_password(view: &TileView) -> bool {
    view.state == StateKind::SecretStoreUnavailable
        || view.hint == Some(Hint::SecretStoreUnavailable)
}

/// Moves the typed password into a message. The buffer is left empty either way, so the
/// value never stays in the UI and never reaches `AppState`.
pub fn submit_password(id: &DeviceId, buf: &mut String) -> Option<Msg> {
    let typed = std::mem::take(buf);
    (!typed.is_empty()).then(|| Msg::EphemeralSecret(id.clone(), SecretString::from(typed)))
}

/// The F3 overlay text: decode path, codec of the playing stream, and frame size.
pub fn debug_text(
    view: Option<&TileView>,
    caps: Option<&Capabilities>,
    size: Option<(u32, u32)>,
) -> String {
    let path = match view.and_then(|v| v.path) {
        Some(DecodePath::Hw) => "HW",
        Some(DecodePath::Cpu) => "CPU",
        None => "-",
    };
    let codec = view
        .and_then(|v| {
            let live = caps?.live.as_ref()?;
            live.streams.iter().find(|s| s.id == v.stream)?.codec
        })
        .map_or_else(|| "-".to_owned(), |c| format!("{c:?}"));
    let stream = view.map_or_else(|| "-".to_owned(), |v| format!("{:?}", v.stream));
    let size = size.map_or_else(|| "-".to_owned(), |(w, h)| format!("{w}x{h}"));
    format!("{path} {codec} {stream} {size}")
}

/// `w`×`h` fitted inside `rect`, centred, keeping the aspect ratio.
pub fn fit(rect: egui::Rect, w: u32, h: u32) -> egui::Rect {
    if w == 0 || h == 0 || rect.width() <= 0.0 || rect.height() <= 0.0 {
        return rect;
    }
    let scale = (rect.width() / w as f32).min(rect.height() / h as f32);
    egui::Rect::from_center_size(rect.center(), egui::vec2(w as f32, h as f32) * scale)
}

/// An empty slot.
pub fn empty(ui: &egui::Ui, rect: egui::Rect) {
    ui.painter().rect_filled(rect, 2.0, BG);
}

/// Draws one tile and returns its messages. `password` is the tile's field buffer.
pub fn show(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    input: &TileInput<'_>,
    password: &mut String,
) -> Vec<Msg> {
    let mut msgs = Vec::new();
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 2.0, BG);
    match input.texture {
        Some((tex, (w, h))) if w > 1 && h > 1 => {
            let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
            painter.image(tex, fit(rect, w, h), uv, egui::Color32::WHITE);
        }
        _ => {
            painter.text(
                rect.center() - egui::vec2(0.0, 22.0),
                egui::Align2::CENTER_CENTER,
                input.name,
                egui::FontId::proportional(16.0),
                egui::Color32::from_gray(140),
            );
        }
    }

    if let Some(view) = input.view {
        let text = i18n::tile_text(view);
        if !text.is_empty() {
            let galley = painter.layout_no_wrap(
                text.to_owned(),
                egui::FontId::proportional(15.0),
                egui::Color32::WHITE,
            );
            let at = egui::Rect::from_center_size(rect.center(), galley.size());
            painter.rect_filled(at.expand(6.0), 4.0, egui::Color32::from_black_alpha(170));
            painter.galley(at.min, galley, egui::Color32::WHITE);
        }
    }

    if input.debug {
        let text = debug_text(input.view, input.caps, input.texture.map(|t| t.1));
        let galley = painter.layout_no_wrap(
            text,
            egui::FontId::monospace(12.0),
            egui::Color32::LIGHT_GREEN,
        );
        let at = rect.min + egui::vec2(6.0, 6.0);
        painter.rect_filled(
            egui::Rect::from_min_size(at, galley.size()).expand(3.0),
            2.0,
            egui::Color32::from_black_alpha(170),
        );
        painter.galley(at, galley, egui::Color32::WHITE);
    }

    if let Some(text) = ptz_hint(input) {
        let galley = painter.layout_no_wrap(
            text.to_owned(),
            egui::FontId::proportional(12.0),
            egui::Color32::from_rgb(255, 200, 90),
        );
        let at = egui::pos2(rect.max.x - galley.size().x - 6.0, rect.min.y + 6.0);
        painter.rect_filled(
            egui::Rect::from_min_size(at, galley.size()).expand(3.0),
            2.0,
            egui::Color32::from_black_alpha(170),
        );
        painter.galley(at, galley, egui::Color32::WHITE);
    }

    let Some(view) = input.view else {
        return msgs;
    };
    let retry = needs_retry(view.state);
    let ask = needs_password(view);
    if !retry && !ask {
        return msgs;
    }
    let controls = egui::Rect::from_center_size(
        rect.center() + egui::vec2(0.0, 44.0),
        egui::vec2(rect.width().min(260.0), 56.0),
    )
    .intersect(rect);
    ui.scope_builder(egui::UiBuilder::new().max_rect(controls), |ui| {
        ui.vertical_centered(|ui| {
            if ask {
                ui.horizontal(|ui| {
                    let field = ui.add(
                        egui::TextEdit::singleline(password)
                            .password(true)
                            .hint_text(PASSWORD_HINT)
                            .desired_width(170.0),
                    );
                    let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if ui.button(SUBMIT).clicked() || enter {
                        msgs.extend(submit_password(input.id, password));
                    }
                });
            }
            if retry && ui.button(RETRY).clicked() {
                msgs.push(Msg::Retry(input.id.clone()));
            }
        });
    });
    msgs
}

#[cfg(test)]
mod tests {
    use camdeck_core::caps::{Codec, LiveCaps, StreamId, StreamInfo};
    use secrecy::ExposeSecret;

    use super::*;

    fn view(state: StateKind) -> TileView {
        TileView {
            state,
            path: Some(DecodePath::Hw),
            hint: None,
            stream: StreamId::Main,
        }
    }

    #[test]
    fn retry_only_in_failed_states() {
        for s in [
            StateKind::AuthFailed,
            StateKind::SecretStoreUnavailable,
            StateKind::ProviderUnavailable,
        ] {
            assert!(needs_retry(s), "{s:?}");
        }
        for s in [
            StateKind::Opening,
            StateKind::Live,
            StateKind::Reconnecting,
            StateKind::DeviceLost,
            StateKind::Closed,
        ] {
            assert!(!needs_retry(s), "{s:?}");
        }
    }

    #[test]
    fn password_field_only_when_secret_store_unavailable() {
        assert!(needs_password(&view(StateKind::SecretStoreUnavailable)));
        assert!(!needs_password(&view(StateKind::AuthFailed)));
    }

    #[test]
    fn submit_password_clears_buffer_at_once() {
        let id = DeviceId::lan("cam-1");
        let mut buf = String::from("FAKE-CODE-123");
        let msg = submit_password(&id, &mut buf);
        assert!(buf.is_empty());
        match msg {
            Some(Msg::EphemeralSecret(d, s)) => {
                assert_eq!(d, id);
                assert_eq!(s.expose_secret(), "FAKE-CODE-123");
            }
            _ => panic!("expected EphemeralSecret"),
        }
        assert!(
            submit_password(&id, &mut buf).is_none(),
            "empty is not sent"
        );
    }

    #[test]
    fn ptz_hint_only_when_the_probe_failed() {
        let id = DeviceId::lan("cam-1");
        let mut input = TileInput {
            id: &id,
            name: "Cam",
            view: None,
            texture: None,
            caps: None,
            debug: false,
            ptz_probe_failed: false,
            ptz_via_cloud: false,
        };
        assert_eq!(ptz_hint(&input), None);
        input.ptz_probe_failed = true;
        assert_eq!(ptz_hint(&input), Some("Không dò được PTZ"));
        input.ptz_via_cloud = true;
        assert_eq!(ptz_hint(&input), Some("PTZ qua đám mây EZVIZ"));
    }

    #[test]
    fn debug_text_shows_path_codec_and_size() {
        let caps = Capabilities {
            live: Some(LiveCaps {
                streams: vec![StreamInfo {
                    id: StreamId::Main,
                    codec: Some(Codec::H265),
                    width: Some(2560),
                    height: Some(1440),
                }],
            }),
            ..Capabilities::default()
        };
        let v = view(StateKind::Live);
        assert_eq!(
            debug_text(Some(&v), Some(&caps), Some((2560, 1440))),
            "HW H265 Main 2560x1440"
        );
        assert_eq!(debug_text(None, None, None), "- - - -");
    }

    #[test]
    fn fit_keeps_aspect() {
        let r = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(400.0, 400.0));
        let f = fit(r, 1600, 900);
        assert_eq!(f.size(), egui::vec2(400.0, 225.0));
        assert_eq!(f.center(), r.center());
    }
}
