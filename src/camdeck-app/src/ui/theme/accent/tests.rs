//! Tests of the accent derivation, the palette cache and the Windows accent refresh.

use super::*;
use crate::ui::theme::{install, palette, run_headless, toggle_colors};

const ALL_PALETTES: [(&str, ThemeMode, &Palette); 2] = [
    ("dark", ThemeMode::Dark, &DARK),
    ("light", ThemeMode::Light, &LIGHT),
];

/// Resets the process-wide accent when a test ends, also on panic.
struct RestoreBlue;
impl Drop for RestoreBlue {
    fn drop(&mut self) {
        set_windows_accent(None);
        set_accent(AccentPref::Blue);
        WINDOWS_ACCENT_READ.with(|m| *lock(m) = None);
    }
}

#[test]
fn palette_for_takes_the_cheap_path_and_still_follows_every_accent_change() {
    let _restore = RestoreBlue;
    let slow = || SLOW_LOOKUPS.with(Cell::get);
    let derived = |pref, mode| derive_accent(accent_seed(pref, None).unwrap(), mode);
    let before = slow();

    set_accent(AccentPref::Teal);
    let teal = palette_for(ThemeMode::Dark);
    assert_eq!(slow(), before + 1, "first use derives the palette");
    for _ in 0..1000 {
        assert!(std::ptr::eq(palette_for(ThemeMode::Dark), teal));
    }
    assert_eq!(slow(), before + 1, "repeat calls must not search the cache");

    // The other mode has its own entry.
    let light = palette_for(ThemeMode::Light);
    assert!(!std::ptr::eq(light, teal));
    assert_eq!(
        light.accent_fill,
        derived(AccentPref::Teal, ThemeMode::Light).accent_fill
    );

    // Switching accent returns the right palette, also when going back to an earlier one.
    set_accent(AccentPref::Rose);
    let rose = palette_for(ThemeMode::Dark);
    assert_eq!(
        rose.accent_fill,
        derived(AccentPref::Rose, ThemeMode::Dark).accent_fill
    );
    assert_ne!(rose.accent_fill, teal.accent_fill);
    set_accent(AccentPref::Teal);
    assert!(std::ptr::eq(palette_for(ThemeMode::Dark), teal));

    // A new Windows reading is a new key; blue bypasses the cache and is the built-in set.
    set_accent(AccentPref::Windows);
    set_windows_accent(Some([200, 40, 90]));
    let first = palette_for(ThemeMode::Dark).accent_fill;
    set_windows_accent(Some([20, 160, 60]));
    assert_ne!(palette_for(ThemeMode::Dark).accent_fill, first);
    set_accent(AccentPref::Blue);
    let slow_before_blue = slow();
    assert_eq!(palette_for(ThemeMode::Dark).accent_fill, DARK.accent_fill);
    assert_eq!(slow(), slow_before_blue, "blue never derives a palette");
}

fn windows_read_stamp() -> Option<Instant> {
    WINDOWS_ACCENT_READ.with(|m| *lock(m))
}

#[test]
fn the_windows_swatch_preview_refreshes_the_cached_accent_before_windows_is_selected() {
    let _restore = RestoreBlue;
    assert!(windows_read_stamp().is_none());
    set_accent(AccentPref::Blue);

    // Other swatches never touch the registry.
    accent_preview(AccentPref::Teal, ThemeMode::Dark);
    assert!(windows_read_stamp().is_none(), "Teal refreshed the accent");

    // The Windows swatch reads it, and shows what it read (blue when nothing was readable).
    let preview = accent_preview(AccentPref::Windows, ThemeMode::Dark);
    assert!(windows_read_stamp().is_some(), "the swatch never refreshed");
    let expected = windows_accent().map_or(DARK.accent_fill, |seed| {
        derive_accent(seed, ThemeMode::Dark).accent_fill
    });
    assert_eq!(preview, expected);

    // A fresh reading is not read again until the refresh interval has passed.
    set_windows_accent(Some([200, 40, 90]));
    let shown = accent_preview(AccentPref::Windows, ThemeMode::Dark);
    assert_eq!(
        shown,
        derive_accent([200, 40, 90], ThemeMode::Dark).accent_fill
    );
}

#[test]
fn windows_accent_refresh_is_throttled_and_keeps_the_last_good_reading() {
    let _restore = RestoreBlue;
    let t0 = Instant::now();
    let reads = std::cell::Cell::new(0);
    let refresh = |at: Duration, reading: Option<[u8; 3]>| {
        refresh_windows_accent_at(t0 + at, || {
            reads.set(reads.get() + 1);
            reading
        });
    };
    let (red, green) = ([200, 40, 90], [20, 160, 60]);

    // Nothing was ever read: a failed read leaves blue.
    refresh(Duration::ZERO, None);
    assert_eq!(windows_accent(), None);
    assert_eq!(reads.get(), 1);

    // Within the interval the registry is not read at all.
    refresh(Duration::from_secs(1), Some(red));
    assert_eq!(reads.get(), 1);
    assert_eq!(windows_accent(), None);

    refresh(Duration::from_secs(2), Some(red));
    assert_eq!(reads.get(), 2);
    assert_eq!(windows_accent(), Some(red));

    // A transient failure keeps the last good colour instead of dropping to blue.
    refresh(Duration::from_secs(4), None);
    assert_eq!(reads.get(), 3);
    assert_eq!(windows_accent(), Some(red));
    set_accent(AccentPref::Windows);
    assert_ne!(palette_for(ThemeMode::Dark), &DARK);

    // A later good read replaces it.
    refresh(Duration::from_secs(6), Some(green));
    assert_eq!(windows_accent(), Some(green));
}

#[test]
fn a_failed_read_keeps_the_last_good_value_and_blue_only_if_there_never_was_one() {
    let a = Some([1, 2, 3]);
    let b = Some([4, 5, 6]);
    assert_eq!(keep_last_good(b, a), b);
    assert_eq!(keep_last_good(None, a), a);
    assert_eq!(keep_last_good(b, None), b);
    assert_eq!(keep_last_good(None, None), None);
}

/// The repaint delay egui reports for the frame in which `sync_accent` ran.
fn repaint_delay_after_sync(ctx: &egui::Context, pref: AccentPref) -> Duration {
    let c = ctx.clone();
    let mut out = ctx.run_ui(egui::RawInput::default(), |_ui| sync_accent(&c, pref));
    out.textures_delta.clear();
    out.viewport_output[&egui::ViewportId::ROOT].repaint_delay
}

#[test]
fn only_the_windows_accent_asks_for_a_repaint_while_idle() {
    let _restore = RestoreBlue;
    let ctx = egui::Context::default();
    install(&ctx);
    // No registry read in this test.
    set_windows_accent(Some([200, 40, 90]));
    WINDOWS_ACCENT_READ.with(|m| {
        *lock(m) = Some(Instant::now());
    });

    // Let the first frames settle (applying the accent asks for an immediate repaint).
    for _ in 0..3 {
        repaint_delay_after_sync(&ctx, AccentPref::Windows);
    }
    assert_eq!(
        repaint_delay_after_sync(&ctx, AccentPref::Windows),
        WINDOWS_ACCENT_REFRESH
    );

    for _ in 0..3 {
        repaint_delay_after_sync(&ctx, AccentPref::Teal);
    }
    assert_eq!(
        repaint_delay_after_sync(&ctx, AccentPref::Teal),
        Duration::MAX,
        "a preset accent must not schedule repaints"
    );
    for _ in 0..3 {
        repaint_delay_after_sync(&ctx, AccentPref::Blue);
    }
    assert_eq!(
        repaint_delay_after_sync(&ctx, AccentPref::Blue),
        Duration::MAX
    );
}

/// Colours Windows might report, on top of the presets: extremes and mid tones.
const WINDOWS_SAMPLES: [[u8; 3]; 8] = [
    [0, 120, 215],
    [0, 0, 0],
    [255, 255, 255],
    [128, 128, 128],
    [255, 0, 0],
    [255, 255, 0],
    [0, 255, 255],
    [70, 70, 80],
];

/// Every colour of a coarse RGB grid: 8 steps per channel, 512 seeds in all.
fn rgb_grid() -> impl Iterator<Item = [u8; 3]> {
    const STEPS: u32 = 8;
    let level = |i: u32| (i * 255 / (STEPS - 1)) as u8;
    (0..STEPS).flat_map(move |r| {
        (0..STEPS).flat_map(move |g| (0..STEPS).map(move |b| [level(r), level(g), level(b)]))
    })
}

#[test]
fn the_rgb_grid_covers_8_steps_per_channel_from_black_to_white() {
    let grid: Vec<[u8; 3]> = rgb_grid().collect();
    assert_eq!(grid.len(), 512);
    assert_eq!(grid.first(), Some(&[0, 0, 0]));
    assert_eq!(grid.last(), Some(&[255, 255, 255]));
    let mut reds: Vec<u8> = grid.iter().map(|c| c[0]).collect();
    reds.dedup();
    assert_eq!(reds, [0, 36, 72, 109, 145, 182, 218, 255]);
}

fn assert_accent_tokens_pass_wcag(name: &str, base: &Palette, t: AccentTokens) {
    let stand_out = contrast(t.accent_fill, base.bg_raised);
    assert!(
        stand_out >= 1.8,
        "{name}: fill vs dialog surface is {stand_out:.2}:1, needs 1.8:1"
    );
    for (what, fill) in [("fill", t.accent_fill), ("hover", t.accent_fill_hover)] {
        let c = contrast(t.on_accent, fill);
        assert!(c >= 4.5, "{name}: text on {what} is {c:.2}:1, needs 4.5:1");
    }
    for (surface, bg) in [
        ("app", base.bg_app),
        ("panel", base.bg_panel),
        ("raised", base.bg_raised),
        ("card", base.bg_card),
        ("input", base.bg_input),
    ] {
        let c = contrast(t.accent, bg);
        assert!(
            c >= 4.5,
            "{name}: accent on {surface} is {c:.2}:1, needs 4.5:1"
        );
    }
    for (surface, bg) in [("hover", base.bg_hover), ("active", base.bg_active)] {
        let c = contrast(t.accent, bg);
        assert!(
            c >= 3.0,
            "{name}: accent on {surface} is {c:.2}:1, needs 3:1"
        );
    }
    // The selected list row: the accent tint carries the text and the accent mark.
    let mode = if base == &DARK {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    let soft = accent_soft(t.accent, base.bg_panel, mode);
    let c = contrast(base.text, soft);
    assert!(c >= 7.0, "{name}: text on accent_soft is {c:.2}:1");
    let c = contrast(base.text_muted, soft);
    assert!(c >= 4.5, "{name}: text_muted on accent_soft is {c:.2}:1");
    // Accent-coloured text (links, the selected row's label) sits on that tint.
    let c = contrast(t.accent, soft);
    assert!(
        c >= 4.5,
        "{name}: accent on accent_soft is {c:.2}:1, needs 4.5:1"
    );
    assert_toggle_on_track_is_visible(name, base, t);
}

/// WCAG 1.4.11: the on-state track of a toggle must stand out from every surface it sits on, and
/// its knob from the track.
fn assert_toggle_on_track_is_visible(name: &str, base: &Palette, t: AccentTokens) {
    let p = Palette {
        accent: t.accent,
        accent_fill: t.accent_fill,
        accent_fill_hover: t.accent_fill_hover,
        on_accent: t.on_accent,
        ..*base
    };
    for hovered in [false, true] {
        let (track, _, knob) = toggle_colors(&p, true, hovered, true);
        for (surface, bg) in [
            ("app", base.bg_app),
            ("panel", base.bg_panel),
            ("raised", base.bg_raised),
            ("card", base.bg_card),
            ("input", base.bg_input),
            ("hover", base.bg_hover),
            ("active", base.bg_active),
        ] {
            let c = contrast(track, bg);
            assert!(
                c >= 3.0,
                "{name}: on-track on {surface} is {c:.2}:1, needs 3:1"
            );
        }
        let c = contrast(knob, track);
        assert!(c >= 3.0, "{name}: knob on the on-track is {c:.2}:1");
    }
}

#[test]
fn every_accent_meets_wcag_aa_in_both_themes() {
    for (mode_name, mode, base) in ALL_PALETTES {
        // The built-in blue tokens.
        assert_accent_tokens_pass_wcag(
            &format!("blue {mode_name}"),
            base,
            AccentTokens {
                accent: base.accent,
                accent_fill: base.accent_fill,
                accent_fill_hover: base.accent_fill_hover,
                on_accent: base.on_accent,
            },
        );
        // Every preset, plus Windows with a coarse grid of every RGB region and some samples.
        for pref in AccentPref::ALL {
            let seeds: Vec<[u8; 3]> = if pref == AccentPref::Windows {
                rgb_grid().chain(WINDOWS_SAMPLES).collect()
            } else {
                accent_seed(pref, None).into_iter().collect()
            };
            for seed in seeds {
                assert_accent_tokens_pass_wcag(
                    &format!("{pref:?} {seed:?} {mode_name}"),
                    base,
                    derive_accent(seed, mode),
                );
            }
        }
    }
}

#[test]
fn windows_accent_without_a_reading_falls_back_to_blue() {
    let _restore = RestoreBlue;
    set_windows_accent(None);
    set_accent(AccentPref::Windows);
    assert_eq!(palette_for(ThemeMode::Dark), &DARK);
    assert_eq!(palette_for(ThemeMode::Light), &LIGHT);
    set_windows_accent(Some([200, 40, 90]));
    assert_ne!(palette_for(ThemeMode::Dark).accent_fill, DARK.accent_fill);
}

#[test]
fn accent_only_changes_accent_tokens_and_never_semantic_colours() {
    let _restore = RestoreBlue;
    for pref in AccentPref::ALL {
        set_windows_accent(Some([200, 40, 90]));
        set_accent(pref);
        for (name, mode, base) in ALL_PALETTES {
            let p = palette_for(mode);
            let same_but_accent = Palette {
                accent: base.accent,
                accent_fill: base.accent_fill,
                accent_fill_hover: base.accent_fill_hover,
                on_accent: base.on_accent,
                accent_soft: base.accent_soft,
                ..*p
            };
            assert_eq!(&same_but_accent, base, "{pref:?} {name}");
            assert_eq!(p.danger, base.danger);
            assert_eq!(p.warning, base.warning);
            assert_eq!(p.success, base.success);
            assert_eq!(p.info, base.info);
            assert_eq!(p.info_bg, base.info_bg);
        }
    }
}

#[test]
fn changing_the_accent_updates_the_live_egui_visuals_without_reinstalling() {
    let _restore = RestoreBlue;
    let ctx = egui::Context::default();
    install(&ctx);
    let fill_of =
        |ctx: &egui::Context, theme: egui::Theme| ctx.style_of(theme).visuals.selection.bg_fill;
    assert_eq!(fill_of(&ctx, egui::Theme::Dark), DARK.accent_fill);

    sync_accent(&ctx, AccentPref::Teal);
    let seed = accent_seed(AccentPref::Teal, None).expect("teal seed");
    let dark = derive_accent(seed, ThemeMode::Dark);
    let light = derive_accent(seed, ThemeMode::Light);
    assert_eq!(fill_of(&ctx, egui::Theme::Dark), dark.accent_fill);
    assert_eq!(fill_of(&ctx, egui::Theme::Light), light.accent_fill);
    assert_ne!(dark.accent_fill, DARK.accent_fill);
    let dark_style = ctx.style_of(egui::Theme::Dark);
    assert_eq!(dark_style.visuals.hyperlink_color, dark.accent);
    assert_eq!(
        dark_style.visuals.widgets.active.bg_stroke.color,
        dark.accent
    );

    // The widgets of the next frame use the new colour.
    run_headless(&ctx, egui::RawInput::default(), |ui| {
        assert_eq!(ui.visuals().selection.bg_fill, dark.accent_fill);
        assert_eq!(palette().accent, dark.accent);
    });

    sync_accent(&ctx, AccentPref::Blue);
    assert_eq!(fill_of(&ctx, egui::Theme::Dark), DARK.accent_fill);
    assert_eq!(fill_of(&ctx, egui::Theme::Light), LIGHT.accent_fill);
}
