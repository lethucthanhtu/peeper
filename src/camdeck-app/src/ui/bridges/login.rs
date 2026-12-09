//! The sign-in form: field model, secret buffers, captcha texture and the form itself.

use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoginFormField {
    pub name: String,
    pub label: String,
    pub secret: bool,
    /// The CAPTCHA picture shown above the field.
    pub image: Option<LoginImage>,
}

pub fn login_form_fields(step: &LoginStep) -> Option<(Vec<LoginFormField>, Option<String>)> {
    let LoginStep::UserInput { fields, error, .. } = step else {
        return None;
    };
    let fields = fields
        .iter()
        .map(|f| LoginFormField {
            name: f.name.clone(),
            label: f.label.clone(),
            secret: f.kind == FieldKind::Secret,
            image: (f.kind == FieldKind::Captcha)
                .then(|| f.image.clone())
                .flatten(),
        })
        .collect();
    Some((fields, error.clone()))
}

/// Moves every field's buffer into a secret value, leaving the buffers empty.
pub fn take_login_values(
    fields: &[LoginFormField],
    buffers: &mut HashMap<String, String>,
) -> BTreeMap<String, SecretString> {
    fields
        .iter()
        .map(|f| {
            let value = buffers
                .get_mut(&f.name)
                .map(std::mem::take)
                .unwrap_or_default();
            (f.name.clone(), SecretString::from(value))
        })
        .collect()
}

/// Empties the CAPTCHA answers, so the bridge sends a new picture instead of checking one.
pub fn take_refresh_values(
    fields: &[LoginFormField],
    buffers: &mut HashMap<String, String>,
) -> BTreeMap<String, SecretString> {
    for f in fields.iter().filter(|f| f.image.is_some()) {
        if let Some(buf) = buffers.get_mut(&f.name) {
            buf.clear();
        }
    }
    take_login_values(fields, buffers)
}

pub(super) const CAPTCHA_MAX_SIDE: u32 = 1024;

/// Decodes a CAPTCHA picture; `None` when it is not a small PNG or JPEG.
pub fn decode_login_image(image: &LoginImage) -> Option<egui::ColorImage> {
    let bytes = B64.decode(&image.data).ok()?;
    crate::picture_cache::decode_color_image(&bytes, &image.mime, CAPTCHA_MAX_SIDE)
}

/// The decoded CAPTCHA of one bridge's sign-in. A new picture only arrives in answer to a
/// submit, and every submit drops this entry, so the login id is enough to tell pictures
/// apart without hashing the image each frame.
pub(super) struct CaptchaTexture {
    pub(super) login_id: String,
    pub(super) texture: Option<egui::TextureHandle>,
}

pub(super) fn captcha_texture(
    ctx: &egui::Context,
    cache: &mut HashMap<String, CaptchaTexture>,
    bridge_id: &str,
    login_id: &str,
    image: &LoginImage,
) -> Option<egui::TextureHandle> {
    if cache.get(bridge_id).is_none_or(|c| c.login_id != login_id) {
        let texture = decode_login_image(image).map(|img| {
            ctx.load_texture(
                format!("captcha-{bridge_id}"),
                img,
                egui::TextureOptions::LINEAR,
            )
        });
        cache.insert(
            bridge_id.to_owned(),
            CaptchaTexture {
                login_id: login_id.to_owned(),
                texture,
            },
        );
    }
    cache.get(bridge_id).and_then(|c| c.texture.clone())
}

pub(super) fn login_form(
    ui: &mut egui::Ui,
    dialogs: &DialogContext<'_>,
    mem: &mut BridgesState,
    id: &str,
    login: LoginKind,
    popup_was_open: bool,
    msgs: &mut Vec<Msg>,
) {
    let Some(step) = lock(dialogs.login_steps).get(id).cloned() else {
        mem.forget_login(id);
        return;
    };
    let LoginStep::UserInput { login_id, .. } = &step else {
        mem.forget_login(id);
        return;
    };
    let Some((fields, error)) = login_form_fields(&step) else {
        mem.forget_login(id);
        return;
    };
    let should_focus_login =
        mem.focused_login.get(id).map(String::as_str) != Some(login_id.as_str());
    if should_focus_login {
        mem.focused_login.insert(id.to_owned(), login_id.clone());
    }
    let pictures: Vec<Option<Option<egui::TextureHandle>>> = fields
        .iter()
        .map(|f| {
            f.image
                .as_ref()
                .filter(|_| login.shows_captcha())
                .map(|image| captcha_texture(ui.ctx(), &mut mem.captcha, id, login_id, image))
        })
        .collect();
    let bufs = mem.buffers.entry(id.to_owned()).or_default();
    let mut field_enter = false;
    let mut refresh = false;
    ui.add_space(space::SM);
    egui::Grid::new(("camdeck.bridges.login", id))
        .num_columns(2)
        .spacing([space::SM, space::SM])
        .show(ui, |ui| {
            for (i, (f, picture)) in fields.iter().zip(pictures).enumerate() {
                if let Some(texture) = picture {
                    ui.label("");
                    ui.horizontal(|ui| {
                        match texture {
                            Some(t) => {
                                ui.add(
                                    egui::Image::new(&t)
                                        .fit_to_original_size(1.5)
                                        .alt_text(i18n::captcha_alt()),
                                );
                            }
                            None => {
                                muted(ui, i18n::captcha_unreadable());
                            }
                        }
                        refresh |= theme::icon_text_button(
                            ui,
                            ButtonKind::Secondary,
                            Some(Icon::Refresh),
                            i18n::captcha_refresh(),
                            true,
                            true,
                        )
                        .clicked();
                    });
                    ui.end_row();
                }
                let name = ui.label(
                    RichText::new(&f.label)
                        .font(theme::font(theme::text::BODY_SM))
                        .color(theme::palette().text_muted),
                );
                let buf = bufs.entry(f.name.clone()).or_default();
                let edit = ui
                    .add(egui::TextEdit::singleline(buf).password(f.secret))
                    .labelled_by(name.id);
                if i == 0 {
                    theme::focus_if(ui, &edit, should_focus_login);
                }
                field_enter |= theme::text_edit_enter(ui, &edit);
                ui.end_row();
            }
        });
    if let Some(e) = error {
        ui.add_space(space::SM);
        theme::error_notice(ui, &e);
    }
    ui.add_space(space::SM);
    let actions = [
        DialogAction::secondary(i18n::cancel()),
        DialogAction::primary(i18n::t(i18n::Key::Submit)),
    ];
    let clicked = theme::dialog_actions(ui, &actions);
    if clicked == Some(0) {
        bufs.values_mut().for_each(String::clear);
        msgs.push(Msg::BridgeLoginCancel(id.to_owned()));
        lock(dialogs.login_steps).remove(id);
        mem.forget_login(id);
    } else if refresh {
        let values = take_refresh_values(&fields, bufs);
        msgs.push(Msg::BridgeLoginSubmit(id.to_owned(), values));
        lock(dialogs.login_steps).remove(id);
        mem.captcha.remove(id);
    } else if clicked == Some(1) || theme::dialog_enter(ui, field_enter, popup_was_open) {
        let values = take_login_values(&fields, bufs);
        msgs.push(Msg::BridgeLoginSubmit(id.to_owned(), values));
        lock(dialogs.login_steps).remove(id);
        mem.forget_login(id);
    }
}
