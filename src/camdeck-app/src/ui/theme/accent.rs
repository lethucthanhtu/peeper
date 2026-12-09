//! The accent colour: which seed the user picked, the palette derived from it, and the calls that
//! apply it to egui's styles.
//!
//! The built-in blue is the [`DARK`] / [`LIGHT`] token set; every other accent is derived once from
//! its seed by [`derive_accent`] so the contrast rules of `docs/design/ui-dna.md` hold for it.

use std::cell::Cell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU8, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use camdeck_config::model::AccentPref;
use camdeck_core::sync::lock;
use eframe::egui::{self, Color32};

use super::{DARK, LIGHT, Palette, ThemeMode, apply_palette, contrast, current_mode};

/// The palette of `mode` with the user's accent colour. Blue is the built-in [`DARK`] / [`LIGHT`]
/// token set; every other accent is derived once from its seed (see [`derive_accent`]) and cached.
///
/// Called many times per frame, so the common path takes no lock: each thread remembers the
/// palette it last got per mode, keyed by the packed effective seed.
pub fn palette_for(mode: ThemeMode) -> &'static Palette {
    let base = match mode {
        ThemeMode::Dark => &DARK,
        ThemeMode::Light => &LIGHT,
    };
    let Some(seed) = effective_seed() else {
        return base;
    };
    let key = pack_seed(seed);
    let slot = mode as usize;
    if let Some((k, p)) = LAST_PALETTE.with(|c| c.get()[slot])
        && k == key
    {
        return p;
    }
    let p = derived_palette(mode, seed, base);
    LAST_PALETTE.with(|c| {
        let mut all = c.get();
        all[slot] = Some((key, p));
        c.set(all);
    });
    p
}

/// The active palette for chrome, dialogs, sidebar, toolbar and empty slots.
pub fn palette() -> &'static Palette {
    palette_for(current_mode())
}

/// The dark palette, for surfaces that stay dark in both modes (video overlays, tile chrome).
pub fn dark() -> &'static Palette {
    palette_for(ThemeMode::Dark)
}

// ---------------------------------------------------------------------------------------------
// Accent colour
// ---------------------------------------------------------------------------------------------

/// Text drawn on a light accent fill (amber, green): near-black, never pure black.
const ACCENT_INK: Color32 = Color32::from_rgb(15, 18, 24);

/// The four accent tokens of one theme mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AccentTokens {
    /// Strokes, focus rings, links, selected tile border.
    pub accent: Color32,
    /// Fill behind `on_accent` text (primary buttons, toggle track, selection).
    pub accent_fill: Color32,
    pub accent_fill_hover: Color32,
    /// Text on `accent_fill`: white or near-black, whichever contrasts more.
    pub on_accent: Color32,
}

ui_global! {
    static ACTIVE_ACCENT: AtomicU8 = AtomicU8::new(0);
}
ui_global! {
    /// `0` = unknown; otherwise `0x0100_0000 | 0xRRGGBB`.
    static WINDOWS_ACCENT: AtomicU32 = AtomicU32::new(0);
}
ui_global! {
    /// Accent seed last applied to egui's styles; `u32::MAX` = never applied.
    static APPLIED_ACCENT: AtomicU32 = AtomicU32::new(u32::MAX);
}
type DerivedKey = (ThemeMode, [u8; 3]);
/// Derived palettes by seed. Shared by every thread: the same seed always gives the same palette.
static DERIVED: Mutex<Vec<(DerivedKey, &'static Palette)>> = Mutex::new(Vec::new());
ui_global! {
    static WINDOWS_ACCENT_READ: Mutex<Option<Instant>> = Mutex::new(None);
}

thread_local! {
    /// The derived palette this thread last used per [`ThemeMode`], with its packed seed key.
    static LAST_PALETTE: Cell<[Option<(u32, &'static Palette)>; 2]> = const { Cell::new([None; 2]) };
    /// How often this thread had to take the locked slow path of [`palette_for`].
    #[cfg(test)]
    static SLOW_LOOKUPS: Cell<usize> = const { Cell::new(0) };
}

/// How often the Windows accent colour is re-read while "Follow Windows accent" is selected.
pub(super) const WINDOWS_ACCENT_REFRESH: Duration = Duration::from_secs(2);

pub fn current_accent() -> AccentPref {
    AccentPref::ALL
        .get(usize::from(
            ACTIVE_ACCENT.with(|a| a.load(Ordering::Relaxed)),
        ))
        .copied()
        .unwrap_or_default()
}

pub fn set_accent(pref: AccentPref) {
    let index = AccentPref::ALL.iter().position(|p| *p == pref).unwrap_or(0);
    ACTIVE_ACCENT.with(|a| a.store(index as u8, Ordering::Relaxed));
}

/// Records the Windows accent colour (`None` = never read, which falls back to blue).
pub fn set_windows_accent(rgb: Option<[u8; 3]>) {
    WINDOWS_ACCENT.with(|a| a.store(rgb.map_or(0, pack_seed), Ordering::Relaxed));
}

pub(super) fn windows_accent() -> Option<[u8; 3]> {
    let v = WINDOWS_ACCENT.with(|a| a.load(Ordering::Relaxed));
    (v != 0).then_some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

/// The seed colour of an accent choice; `None` means the built-in blue tokens.
pub fn accent_seed(pref: AccentPref, windows: Option<[u8; 3]>) -> Option<[u8; 3]> {
    match pref {
        AccentPref::Blue => None,
        AccentPref::Teal => Some([13, 148, 136]),
        AccentPref::Green => Some([22, 163, 74]),
        AccentPref::Amber => Some([245, 158, 11]),
        AccentPref::Rose => Some([225, 29, 72]),
        AccentPref::Violet => Some([124, 58, 237]),
        AccentPref::Graphite => Some([100, 110, 125]),
        AccentPref::Windows => windows,
    }
}

fn effective_seed() -> Option<[u8; 3]> {
    accent_seed(current_accent(), windows_accent())
}

pub(super) fn derived_palette(mode: ThemeMode, seed: [u8; 3], base: &Palette) -> &'static Palette {
    #[cfg(test)]
    SLOW_LOOKUPS.with(|n| n.set(n.get() + 1));
    let mut cache = lock(&DERIVED);
    if let Some((_, p)) = cache.iter().find(|(k, _)| *k == (mode, seed)) {
        return p;
    }
    let t = derive_accent(seed, mode);
    // Bounded by the presets plus the few colours Windows reports in one session.
    let p: &'static Palette = Box::leak(Box::new(Palette {
        accent: t.accent,
        accent_fill: t.accent_fill,
        accent_fill_hover: t.accent_fill_hover,
        on_accent: t.on_accent,
        accent_soft: accent_soft(t.accent, base.bg_panel, mode),
        ..*base
    }));
    cache.push(((mode, seed), p));
    p
}

/// The accent tint of selected rows and chips: 16 % (dark) or 12 % (light) of `accent` over
/// `surface`, opaque so text contrast can be checked against it.
pub fn accent_soft(accent: Color32, surface: Color32, mode: ThemeMode) -> Color32 {
    let t = match mode {
        ThemeMode::Dark => 0.16,
        ThemeMode::Light => 0.12,
    };
    mix(surface, accent, t)
}

pub(super) fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let ch = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    Color32::from_rgb(ch(a.r(), b.r()), ch(a.g(), b.g()), ch(a.b(), b.b()))
}

/// Derives the accent tokens of `mode` from one seed colour so that
/// - `accent` is >= 4.5:1 on every surface text sits on, on its own `accent_soft` tint and >= 3:1
///   on hover / selected rows (so it also serves as the toggle on-track, WCAG 1.4.11),
/// - `on_accent` is >= 4.5:1 on `accent_fill` and on `accent_fill_hover`.
///
/// The seed is moved toward white (dark mode) or black (light mode) only as far as needed, so a
/// seed that already passes is kept as is.
pub fn derive_accent(seed: [u8; 3], mode: ThemeMode) -> AccentTokens {
    let seed = Color32::from_rgb(seed[0], seed[1], seed[2]);
    let (base, toward) = match mode {
        ThemeMode::Dark => (&DARK, Color32::WHITE),
        ThemeMode::Light => (&LIGHT, Color32::BLACK),
    };
    let text_surfaces = [
        base.bg_app,
        base.bg_panel,
        base.bg_raised,
        base.bg_card,
        base.bg_input,
    ];
    let row_surfaces = [base.bg_hover, base.bg_active];
    let min_contrast = |c: Color32, surfaces: &[Color32]| {
        surfaces
            .iter()
            .map(|s| contrast(c, *s))
            .fold(f32::MAX, f32::min)
    };
    // The tint grows toward the accent, so on dark it lightens and eats into the accent's margin.
    let on_soft = |c: Color32| contrast(c, accent_soft(c, base.bg_panel, mode));
    let accent = (0..=50)
        .map(|i| mix(seed, toward, i as f32 * 0.02))
        .find(|c| {
            min_contrast(*c, &text_surfaces) >= 4.5
                && min_contrast(*c, &row_surfaces) >= 3.0
                && on_soft(*c) >= 4.5
        })
        .unwrap_or(toward);

    let text_on = |fill: Color32| {
        if contrast(Color32::WHITE, fill) >= contrast(ACCENT_INK, fill) {
            Color32::WHITE
        } else {
            ACCENT_INK
        }
    };
    // The fill must carry its text at 4.5:1 and still stand out from the dialog surface, so a
    // near-white seed in light mode or a near-black seed in dark mode cannot vanish. Darker
    // steps come first, then lighter ones; if no step does both, text contrast wins.
    let text_ok = |f: &Color32| contrast(text_on(*f), *f) >= 4.5;
    let steps: Vec<Color32> = (0..=50)
        .map(|i| mix(seed, Color32::BLACK, i as f32 * 0.02))
        .chain((1..=50).map(|i| mix(seed, Color32::WHITE, i as f32 * 0.02)))
        .collect();
    let accent_fill = steps
        .iter()
        .copied()
        .find(|f| text_ok(f) && contrast(*f, base.bg_raised) >= 1.8)
        .or_else(|| steps.iter().copied().find(text_ok))
        .unwrap_or(Color32::BLACK);
    let on_accent = text_on(accent_fill);
    // Hover moves away from the text colour, so the text contrast only grows.
    let away = if on_accent == Color32::WHITE {
        Color32::BLACK
    } else {
        Color32::WHITE
    };
    AccentTokens {
        accent,
        accent_fill,
        accent_fill_hover: mix(accent_fill, away, 0.12),
        on_accent,
    }
}

/// The primary-fill colour of `pref` in `mode`, for the Settings swatches. The Windows swatch
/// refreshes the cached Windows accent first (throttled), so it is right before Windows is picked.
pub fn accent_preview(pref: AccentPref, mode: ThemeMode) -> Color32 {
    let base = match mode {
        ThemeMode::Dark => &DARK,
        ThemeMode::Light => &LIGHT,
    };
    if pref == AccentPref::Windows {
        refresh_windows_accent();
    }
    match accent_seed(pref, windows_accent()) {
        None => base.accent_fill,
        Some(seed) => derive_accent(seed, mode).accent_fill,
    }
}

/// Re-reads the Windows accent at most every [`WINDOWS_ACCENT_REFRESH`].
fn refresh_windows_accent() {
    refresh_windows_accent_at(Instant::now(), crate::single_instance::system_accent_colour);
}

/// [`refresh_windows_accent`] with the clock and the registry read passed in, for tests.
pub(super) fn refresh_windows_accent_at(now: Instant, read: impl FnOnce() -> Option<[u8; 3]>) {
    let due = WINDOWS_ACCENT_READ.with(|m| {
        let mut last = lock(m);
        if last.is_some_and(|t| now.saturating_duration_since(t) < WINDOWS_ACCENT_REFRESH) {
            return false;
        }
        *last = Some(now);
        true
    });
    if due {
        set_windows_accent(keep_last_good(read(), windows_accent()));
    }
}

/// A failed read keeps the last colour that was read; blue is used only while none ever was.
pub(super) fn keep_last_good(read: Option<[u8; 3]>, last: Option<[u8; 3]>) -> Option<[u8; 3]> {
    read.or(last)
}

/// `0x0100_0000 | 0xRRGGBB`; `0` is reserved for "no seed" (blue).
fn pack_seed([r, g, b]: [u8; 3]) -> u32 {
    0x0100_0000 | u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b)
}

/// The packed effective seed; changes exactly when the applied accent colour changes.
fn applied_accent_key() -> u32 {
    effective_seed().map_or(0, pack_seed)
}

/// Records that egui's styles carry the current accent, so [`sync_accent`] skips a rewrite.
pub(super) fn mark_accent_applied() {
    APPLIED_ACCENT.with(|a| a.store(applied_accent_key(), Ordering::Relaxed));
}

/// Syncs the active accent with the user's [`AccentPref`] and, when the effective colour changed,
/// rewrites egui's dark and light styles so it shows on the next frame. Cheap when nothing changed.
pub fn sync_accent(ctx: &egui::Context, pref: AccentPref) {
    if pref == AccentPref::Windows {
        refresh_windows_accent();
        // The registry is polled, so wake up even when the app is otherwise idle.
        ctx.request_repaint_after(WINDOWS_ACCENT_REFRESH);
    }
    set_accent(pref);
    let key = applied_accent_key();
    if APPLIED_ACCENT.with(|a| a.swap(key, Ordering::Relaxed)) != key {
        apply_styles(ctx);
        ctx.request_repaint();
    }
}

pub(super) fn apply_styles(ctx: &egui::Context) {
    ctx.style_mut_of(egui::Theme::Dark, |s| apply_palette(s, ThemeMode::Dark));
    ctx.style_mut_of(egui::Theme::Light, |s| apply_palette(s, ThemeMode::Light));
}

#[cfg(test)]
mod tests;
