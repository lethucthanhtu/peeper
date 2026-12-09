//! Tests for the About dialog.

use super::*;

#[test]
fn the_notices_and_licence_links_use_different_glyphs() {
    assert_ne!(NOTICES_ICON, LICENCE_ICON);
}

#[test]
fn the_credit_is_in_both_languages() {
    for lang in [i18n::Lang::En, i18n::Lang::Vi] {
        assert!(i18n::tr(lang, Key::AboutMadeBy).contains("Le Thuc Thanh Tu"));
    }
}

#[test]
fn version_info_contains_version_os_build_and_no_personal_data() {
    let info = version_info_text();
    assert!(info.contains(brand::APP_NAME), "missing app name: {info}");
    assert!(
        info.contains(env!("CARGO_PKG_VERSION")),
        "missing version: {info}"
    );
    assert!(info.contains("OS:"), "missing OS line: {info}");
    assert!(
        info.contains(std::env::consts::ARCH),
        "missing arch: {info}"
    );
    assert!(info.contains("Build:"), "missing Build line: {info}");
    assert!(
        !info.contains('@')
            && !info.contains('\\')
            && !info.contains(":/")
            && !info.contains("/Users/")
            && !info.contains("/home/"),
        "version info must not contain emails or paths: {info}"
    );
    for env_key in ["USERNAME", "USER", "USERPROFILE", "HOME", "COMPUTERNAME"] {
        if let Ok(val) = std::env::var(env_key)
            && val.len() >= 3
        {
            assert!(
                !info
                    .to_ascii_lowercase()
                    .contains(&val.to_ascii_lowercase()),
                "version info leaked {env_key}: {info}"
            );
        }
    }
}

fn render(status: UpdateStatus) -> Vec<Msg> {
    use std::path::Path;

    use camdeck_config::model::{Config, Layout};
    use camdeck_config::paths::DataDir;

    let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
    let mut state = AppState::new(&dir, &Config::default(), Layout::default());
    state.update = status;
    let ctx = egui::Context::default();
    i18n::install_fonts(&ctx);
    theme::install(&ctx);
    let mut mem = AboutState::default();
    let mut msgs = Vec::new();
    for _ in 0..2 {
        theme::run_headless(&ctx, egui::RawInput::default(), |ui| {
            msgs = show_body(ui, &state, &mut mem);
        });
    }
    msgs
}

#[test]
fn the_about_body_renders_in_every_update_state_without_messages() {
    use crate::update::UpdateError;
    for status in [
        UpdateStatus::Idle,
        UpdateStatus::Checking,
        UpdateStatus::UpToDate,
        UpdateStatus::NoReleases,
        UpdateStatus::Installing,
        UpdateStatus::Failed(UpdateError::HashMismatch),
    ] {
        assert!(render(status).is_empty());
    }
}

#[test]
fn about_renders_hearth_chips_licence_and_up_to_date_badge_without_email() {
    use std::path::Path;

    use camdeck_config::model::{Config, Layout};
    use camdeck_config::paths::DataDir;

    let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
    let mut state = AppState::new(&dir, &Config::default(), Layout::default());
    state.update = UpdateStatus::UpToDate;
    let ctx = egui::Context::default();
    i18n::install_fonts(&ctx);
    theme::install(&ctx);
    let mut mem = AboutState::default();
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(440.0, 1200.0),
        )),
        ..Default::default()
    };
    let mut out = ctx.run_ui(input, |ui| {
        let _ = show_body(ui, &state, &mut mem);
    });
    out.textures_delta.clear();
    let mut texts = Vec::new();
    for clipped in &out.shapes {
        if let egui::epaint::Shape::Text(t) = &clipped.shape {
            texts.push(t.galley.text().to_owned());
        }
    }
    for tech in STACK_CHIPS {
        assert!(
            texts.iter().any(|t| t == tech),
            "expected stack chip {tech:?} in {texts:?}"
        );
    }
    assert!(
        texts.iter().any(|t| t == i18n::t(Key::AboutUpToDateChip)),
        "expected up-to-date chip in {texts:?}"
    );
    assert!(
        texts.iter().any(|t| t.contains(LICENCE_NAME)),
        "expected licence name {LICENCE_NAME:?} in {texts:?}"
    );
    assert!(
        texts.iter().all(|t| !t.contains('@')),
        "About page must not publish any email address: {texts:?}"
    );
}

fn release() -> crate::update::Release {
    use crate::update::{Asset, Release, Version};
    let asset = |name: &str| Asset {
        name: name.into(),
        url: format!("https://example.invalid/{name}"),
        size: 2048,
    };
    Release {
        version: Version::parse("9.9.9").unwrap().0,
        notes: "## What's new\n- **Bold** note".into(),
        page_url: "https://example.invalid/release".into(),
        msi: asset("Peeper-9.9.9-x64.msi"),
        sha256: asset("Peeper-9.9.9-x64.msi.sha256"),
    }
}

fn state_with(status: UpdateStatus) -> AppState {
    use std::path::Path;

    use camdeck_config::model::{Config, Layout};
    use camdeck_config::paths::DataDir;

    let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
    let mut state = AppState::new(&dir, &Config::default(), Layout::default());
    state.update = status;
    state
}

fn harness(status: UpdateStatus) -> egui_kittest::Harness<'static, (AppState, Vec<Msg>)> {
    let mut h = egui_kittest::Harness::builder()
        .with_size(egui::vec2(460.0, 1400.0))
        .with_context_setup(|ctx| {
            i18n::install_fonts(ctx);
            theme::install(ctx);
        })
        .build_ui_state(
            |ui, (st, sent): &mut (AppState, Vec<Msg>)| {
                let mut mem = AboutState::default();
                sent.extend(show_body(ui, st, &mut mem));
            },
            (state_with(status), Vec::new()),
        );
    h.run();
    h
}

fn ready() -> UpdateStatus {
    use crate::update::VerifiedMsi;
    UpdateStatus::Ready(
        release(),
        VerifiedMsi {
            path: "E:\\unused\\Peeper-9.9.9-x64.msi".into(),
            size: 2048,
            sha256: "ab".repeat(32),
        },
    )
}

#[test]
fn a_found_update_points_to_the_update_dialog_instead_of_duplicating_it() {
    use egui_kittest::kittest::Queryable;

    for status in [UpdateStatus::Available(release()), ready()] {
        let mut h = harness(status);
        // One button, "View update"; no second download button, release link or raw notes.
        assert!(h.query_by_label(i18n::t(Key::UpdateDownload)).is_none());
        assert!(h.query_by_label(i18n::t(Key::UpdateReleasePage)).is_none());
        assert!(h.query_by_label("What's new").is_none());
        assert!(h.query_by_label("## What's new").is_none());
        h.get_by_label(i18n::t(Key::UpdateView)).click();
        h.run();
        assert!(matches!(h.state().1.as_slice(), [Msg::OpenUpdate]));
    }
}

#[test]
fn headings_nest_under_one_level_one_title() {
    use egui::accesskit::Role;
    use egui_kittest::kittest::{NodeT, Queryable};

    let h = harness(UpdateStatus::Available(release()));
    let levels: Vec<(String, Option<usize>)> = h
        .query_all_by_role(Role::Heading)
        .map(|n| {
            (
                n.accesskit_node().label().unwrap_or_default(),
                n.accesskit_node().level(),
            )
        })
        .collect();
    let level_of = |label: &str| {
        levels
            .iter()
            .find(|(l, _)| l == label)
            .unwrap_or_else(|| panic!("no heading {label:?} in {levels:?}"))
            .1
    };
    assert_eq!(level_of(brand::APP_NAME), Some(HEADING_TITLE));
    assert_eq!(
        level_of(i18n::t(Key::AboutSectionProject)),
        Some(HEADING_SECTION)
    );
    assert_eq!(
        level_of(i18n::t(Key::AboutSectionLegal)),
        Some(HEADING_SECTION)
    );
    assert_eq!(
        level_of(i18n::t(Key::AboutBuiltWith)),
        Some(HEADING_SECTION)
    );
    assert_eq!(
        level_of(&i18n::update_available("9.9.9")),
        Some(HEADING_SECTION)
    );
    let titles = levels.iter().filter(|(_, l)| *l == Some(HEADING_TITLE));
    assert_eq!(titles.count(), 1, "{levels:?}");
}
