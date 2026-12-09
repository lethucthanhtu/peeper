//! The plain words of an AI agent prompt: who is asking and what the call would do.
//!
//! Camera names, preset names and the agent's own name come from outside, so everything shown is
//! cleaned of control, invisible and look-alike formatting characters and cut to a short length.
//! Every wording is an i18n key (`Mcp*`), so the prompt follows the display language.

use camdeck_mcp_proto::{Call, MAX_PTZ_MS, camera_id};

use crate::i18n::{self, Key};
use crate::state::AppState;

/// Longest name or preset shown in a prompt, in characters.
const MAX_SHOWN: usize = 80;

/// Characters a person cannot see or that reorder text, beyond what
/// `camdeck_bridge::text::is_invisible` already covers: the remaining format characters (Cf),
/// line and paragraph separators (Zl, Zp) and private-use characters (Co).
fn is_hidden(c: char) -> bool {
    c.is_control()
        || camdeck_bridge::text::is_invisible(c)
        || matches!(
            c,
            '\u{0600}'..='\u{0605}'
                | '\u{06DD}'
                | '\u{070F}'
                | '\u{08E2}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{110BD}'
                | '\u{110CD}'
                | '\u{1BCA0}'..='\u{1BCA3}'
                | '\u{E000}'..='\u{F8FF}'
                | '\u{F0000}'..='\u{FFFFD}'
                | '\u{100000}'..='\u{10FFFD}'
        )
}

/// `value` without hidden characters, cut to [`MAX_SHOWN`] characters and trimmed.
pub fn clean(value: &str) -> String {
    let shown: String = value
        .chars()
        .filter(|c| !is_hidden(*c))
        .take(MAX_SHOWN)
        .collect();
    shown.trim().to_owned()
}

/// The agent's self-reported name for display, or a neutral fallback.
pub fn plain_client(value: &str) -> String {
    let name = clean(value);
    if name.is_empty() {
        "AI agent".to_owned()
    } else {
        name
    }
}

/// What `call` would do, in the display language, naming cameras as the sidebar does.
pub fn action(call: &Call, state: &AppState) -> String {
    describe(call, &|id| {
        state
            .cameras
            .iter()
            .find(|camera| camera_id(camera.id.as_str()) == id)
            .map(|camera| clean(&state.display_name(&camera.id)))
    })
}

fn fill(key: Key, pairs: &[(&str, &str)]) -> String {
    pairs
        .iter()
        .fold(i18n::t(key).to_owned(), |text, (name, value)| {
            text.replace(&format!("{{{name}}}"), value)
        })
}

fn describe(call: &Call, name_of: &dyn Fn(&str) -> Option<String>) -> String {
    let camera = |id: &str| {
        name_of(id)
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| i18n::t(Key::McpCameraFallback).to_owned())
    };
    let on_off = |on: bool, yes: Key, no: Key| i18n::t(if on { yes } else { no }).to_owned();
    match call {
        Call::Hello { .. } => i18n::t(Key::McpActHello).to_owned(),
        Call::AppStatus => i18n::t(Key::McpActAppStatus).to_owned(),
        Call::ListCameras => i18n::t(Key::McpActListCameras).to_owned(),
        Call::GetEco => i18n::t(Key::McpActGetEco).to_owned(),
        Call::UpdateStatus => i18n::t(Key::McpActUpdateStatus).to_owned(),
        Call::Snapshot { camera: id } => fill(Key::McpActSnapshot, &[("camera", &camera(id))]),
        Call::RecentAlarms { limit, pictures } => fill(
            if *pictures {
                Key::McpActAlarmsPictures
            } else {
                Key::McpActAlarms
            },
            &[("n", &limit.to_string())],
        ),
        Call::FocusCamera { camera: id } => fill(Key::McpActFocus, &[("camera", &camera(id))]),
        Call::SetLayout { grid, page } => {
            let (grid, page) = (grid.map(|g| g.to_string()), page.map(|p| p.to_string()));
            match (grid, page) {
                (Some(g), Some(p)) => {
                    fill(Key::McpActLayoutGridPage, &[("grid", &g), ("page", &p)])
                }
                (Some(g), None) => fill(Key::McpActLayoutGrid, &[("grid", &g)]),
                (None, Some(p)) => fill(Key::McpActLayoutPage, &[("page", &p)]),
                (None, None) => i18n::t(Key::McpActLayoutNone).to_owned(),
            }
        }
        Call::Recording { camera: id, on } => fill(
            if *on {
                Key::McpActRecordOn
            } else {
                Key::McpActRecordOff
            },
            &[("camera", &camera(id))],
        ),
        Call::SetEco { on } => on_off(*on, Key::McpActEcoOn, Key::McpActEcoOff),
        Call::SetDetection { camera: id, on } => fill(
            if *on {
                Key::McpActDetectOn
            } else {
                Key::McpActDetectOff
            },
            &[("camera", &camera(id))],
        ),
        Call::PtzMove {
            camera: id,
            pan,
            tilt,
            zoom,
            duration_ms,
        } => fill(
            Key::McpActPtzMove,
            &[
                ("camera", &camera(id)),
                ("direction", &direction(*pan, *tilt, *zoom)),
                ("ms", &(*duration_ms).clamp(50, MAX_PTZ_MS).to_string()),
            ],
        ),
        Call::PtzGoto { camera: id, preset } => fill(
            Key::McpActPtzGoto,
            &[("camera", &camera(id)), ("preset", &clean(preset))],
        ),
    }
}

/// The directions of a pan, tilt and zoom move, such as "left, up".
fn direction(pan: f32, tilt: f32, zoom: f32) -> String {
    let mut parts = Vec::new();
    for (value, negative, positive) in [
        (pan, Key::McpDirLeft, Key::McpDirRight),
        (tilt, Key::McpDirDown, Key::McpDirUp),
        (zoom, Key::McpDirZoomOut, Key::McpDirZoomIn),
    ] {
        if value > 0.0 {
            parts.push(i18n::t(positive));
        } else if value < 0.0 {
            parts.push(i18n::t(negative));
        }
    }
    parts.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Lang;

    fn names(id: &str) -> Option<String> {
        (id == "cam-1").then(|| "Front door".to_owned())
    }

    #[test]
    fn a_name_loses_control_bidi_zero_width_tag_and_separator_characters() {
        let dirty = "Fr\u{0007}ont\u{202E} d\u{200B}oor\u{E0041}\u{2028}\u{E000}\u{0605}";
        assert_eq!(clean(dirty), "Front door");
    }

    #[test]
    fn a_name_is_cut_to_eighty_characters() {
        assert_eq!(clean(&"a".repeat(200)).chars().count(), MAX_SHOWN);
    }

    #[test]
    fn an_empty_or_hidden_client_name_falls_back_to_ai_agent() {
        assert_eq!(plain_client(""), "AI agent");
        assert_eq!(plain_client("\u{202E}\u{200B}  "), "AI agent");
        assert_eq!(plain_client("Claude Code"), "Claude Code");
    }

    #[test]
    fn a_layout_change_says_the_grid_and_the_page_not_debug_output() {
        i18n::set_lang(Lang::En);
        let text = describe(
            &Call::SetLayout {
                grid: Some(4),
                page: Some(2),
            },
            &names,
        );
        assert_eq!(text, "Show 4 tiles per page and go to page 2");
        let none = describe(
            &Call::SetLayout {
                grid: None,
                page: None,
            },
            &names,
        );
        assert!(!none.contains("None") && !none.contains("Some"));
    }

    #[test]
    fn a_move_names_the_direction_and_the_clamped_duration() {
        i18n::set_lang(Lang::En);
        let text = describe(
            &Call::PtzMove {
                camera: "cam-1".into(),
                pan: -0.5,
                tilt: 1.0,
                zoom: 0.0,
                duration_ms: 99_999,
            },
            &names,
        );
        assert_eq!(
            text,
            format!("Move Front door: left, up, for {MAX_PTZ_MS} ms")
        );
    }

    #[test]
    fn an_unknown_camera_gets_a_translated_fallback_in_both_languages() {
        let call = Call::Snapshot {
            camera: "cam-9".into(),
        };
        i18n::set_lang(Lang::En);
        assert_eq!(describe(&call, &names), "Take a snapshot from a camera");
        i18n::set_lang(Lang::Vi);
        assert_eq!(describe(&call, &names), "Chụp ảnh từ một camera");
    }

    #[test]
    fn every_call_has_wording_with_no_placeholder_left() {
        i18n::set_lang(Lang::En);
        let calls = [
            Call::AppStatus,
            Call::ListCameras,
            Call::GetEco,
            Call::UpdateStatus,
            Call::SetEco { on: false },
            Call::Snapshot {
                camera: "cam-1".into(),
            },
            Call::RecentAlarms {
                limit: 5,
                pictures: true,
            },
            Call::FocusCamera {
                camera: "cam-1".into(),
            },
            Call::Recording {
                camera: "cam-1".into(),
                on: true,
            },
            Call::SetDetection {
                camera: "cam-1".into(),
                on: false,
            },
            Call::PtzGoto {
                camera: "cam-1".into(),
                preset: "Door".into(),
            },
        ];
        for call in calls {
            let text = describe(&call, &names);
            assert!(!text.is_empty() && !text.contains('{'), "{text}");
        }
    }
}
