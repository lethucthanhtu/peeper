//! Runtime approval prompt for MCP tool calls.

use eframe::egui;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prompt {
    pub id: u64,
    pub client: String,
    pub action: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Once,
    Session,
    Deny,
}

#[derive(Default)]
pub struct State {
    pub prompts: Vec<Prompt>,
    pub choice: Option<(u64, Choice)>,
    focused: Option<u64>,
}

pub fn plain_client(value: &str) -> String {
    let clean: String = value
        .chars()
        .filter(|c| {
            !c.is_control() && !matches!(*c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
        .take(80)
        .collect();
    if clean.trim().is_empty() {
        "AI agent".into()
    } else {
        clean
    }
}

pub fn show(ctx: &egui::Context, state: &mut State) {
    let Some(prompt) = state.prompts.first() else {
        state.choice = None;
        state.focused = None;
        return;
    };
    ctx.request_repaint_after(std::time::Duration::from_secs(1));
    let (title, wants) = match crate::i18n::current() {
        crate::i18n::Lang::Vi => ("Yêu cầu từ tác nhân AI", "muốn thực hiện:"),
        crate::i18n::Lang::En => ("AI agent request", "wants to:"),
    };
    egui::Window::new(title)
        .id(egui::Id::unique("camdeck.mcp.confirmation"))
        .collapsible(false)
        .resizable(false)
        .show(ctx, |ui| {
            ui.ctx().accesskit_node_builder(ui.unique_id(), |node| {
                node.set_role(egui::accesskit::Role::Dialog);
                node.set_label(title);
                node.set_modal();
            });
            ui.label(format!("{} {wants}", prompt.client));
            ui.label(&prompt.action);
            ui.horizontal(|ui| {
                let (once, session, deny) = match crate::i18n::current() {
                    crate::i18n::Lang::Vi => ("Cho phép một lần", "Cho phép phiên này", "Từ chối"),
                    crate::i18n::Lang::En => ("Allow once", "Allow for session", "Deny"),
                };
                let once_response = ui.button(once);
                if once_response.clicked() {
                    state.choice = Some((prompt.id, Choice::Once));
                }
                let session_response = ui.button(session);
                if session_response.clicked() {
                    state.choice = Some((prompt.id, Choice::Session));
                }
                let deny_response = ui.button(deny);
                if state.focused != Some(prompt.id) {
                    deny_response.request_focus();
                    state.focused = Some(prompt.id);
                }
                if deny_response.clicked()
                    || (deny_response.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                {
                    state.choice = Some((prompt.id, Choice::Deny));
                }
            });
        });
}

fn clean(value: &str) -> String {
    let value: String = value
        .chars()
        .filter(|c| {
            !c.is_control() && !matches!(*c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
        .take(80)
        .collect();
    value.trim().to_owned()
}

pub fn action(call: &camdeck_mcp_proto::Call, state: &crate::state::AppState) -> String {
    let vi = crate::i18n::current() == crate::i18n::Lang::Vi;
    let camera_name = |id: &str| {
        state
            .cameras
            .iter()
            .find(|camera| camdeck_mcp_proto::camera_id(camera.id.as_str()) == id)
            .map(|camera| clean(&state.display_name(&camera.id)))
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| "selected camera".into())
    };
    match call {
        camdeck_mcp_proto::Call::AppStatus => {
            if vi {
                "Đọc trạng thái ứng dụng".into()
            } else {
                "Read app status".into()
            }
        }
        camdeck_mcp_proto::Call::ListCameras => {
            if vi {
                "Liệt kê camera".into()
            } else {
                "List cameras".into()
            }
        }
        camdeck_mcp_proto::Call::Snapshot { camera } => format!(
            "{} {}",
            if vi {
                "Chụp ảnh camera"
            } else {
                "Take a snapshot from"
            },
            camera_name(camera)
        ),
        camdeck_mcp_proto::Call::RecentAlarms { limit, pictures } => {
            if vi {
                format!(
                    "Xem {limit} cảnh báo gần đây{}",
                    if *pictures { " kèm ảnh" } else { "" }
                )
            } else {
                format!(
                    "Read {limit} recent alarms{}",
                    if *pictures { " with pictures" } else { "" }
                )
            }
        }
        camdeck_mcp_proto::Call::GetEco => {
            if vi {
                "Đọc chế độ Eco".into()
            } else {
                "Read Eco mode".into()
            }
        }
        camdeck_mcp_proto::Call::UpdateStatus => {
            if vi {
                "Kiểm tra trạng thái cập nhật".into()
            } else {
                "Check update status".into()
            }
        }
        camdeck_mcp_proto::Call::FocusCamera { camera } => format!(
            "{} {}",
            if vi {
                "Hiển thị camera"
            } else {
                "Focus camera"
            },
            camera_name(camera)
        ),
        camdeck_mcp_proto::Call::SetLayout { grid, page } => {
            if vi {
                format!("Đổi bố cục (lưới {grid:?}, trang {page:?})")
            } else {
                format!("Change layout (grid {grid:?}, page {page:?})")
            }
        }
        camdeck_mcp_proto::Call::Recording { camera, on } => {
            if vi {
                format!(
                    "{} ghi hình {}",
                    if *on { "Bắt đầu" } else { "Dừng" },
                    camera_name(camera)
                )
            } else {
                format!(
                    "{} recording on {}",
                    if *on { "Start" } else { "Stop" },
                    camera_name(camera)
                )
            }
        }
        camdeck_mcp_proto::Call::SetEco { on } => format!(
            "{} Eco {}",
            if vi { "Chuyển" } else { "Turn" },
            if vi {
                if *on { "bật" } else { "tắt" }
            } else if *on {
                "on"
            } else {
                "off"
            }
        ),
        camdeck_mcp_proto::Call::SetDetection { camera, on } => {
            if vi {
                format!(
                    "{} phát hiện trên {}",
                    if *on { "Bật" } else { "Tắt" },
                    camera_name(camera)
                )
            } else {
                format!(
                    "{} detection on {}",
                    if *on { "Enable" } else { "Disable" },
                    camera_name(camera)
                )
            }
        }
        camdeck_mcp_proto::Call::PtzMove { camera, .. } => format!(
            "{} {}",
            if vi {
                "Di chuyển camera"
            } else {
                "Move camera"
            },
            camera_name(camera)
        ),
        camdeck_mcp_proto::Call::PtzGoto { camera, preset } => format!(
            "{} {} {} {}",
            if vi {
                "Di chuyển camera"
            } else {
                "Move camera"
            },
            camera_name(camera),
            if vi { "đến vị trí" } else { "to preset" },
            clean(preset)
        ),
        _ => format!("{} {}", if vi { "Thực hiện" } else { "Run" }, call.name()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::kittest::Queryable;

    #[test]
    fn prompt_is_an_accessible_dialog_and_enter_activates_default_deny() {
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(640.0, 360.0))
            .with_context_setup(|ctx| {
                crate::i18n::install_fonts(ctx);
                crate::ui::theme::install(ctx);
            })
            .build_ui_state(
                |ui, state: &mut State| {
                    show(ui.ctx(), state);
                },
                State {
                    prompts: vec![Prompt {
                        id: 7,
                        client: "Test client".into(),
                        action: "Turn Eco on".into(),
                    }],
                    ..State::default()
                },
            );
        harness.run();
        assert!(
            harness
                .query_all_by_role(egui::accesskit::Role::Dialog)
                .count()
                > 0
        );
        harness.key_press(egui::Key::Enter);
        harness.run();
        assert_eq!(harness.state().choice, Some((7, Choice::Deny)));
    }
}
