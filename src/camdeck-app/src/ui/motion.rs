//! Reduced motion, one switch for every animated surface (UX-33), and the one fade length
//! they share (UX-71).
//!
//! Motion is reduced when either the `[ui] reduce_motion` setting is on or Windows has
//! "Show animations in Windows" off. The OS answer is cached in the egui context and read
//! again only every [`OS_POLL_SECS`], never every frame. The setting reaches this module
//! through [`set_from_config`], which the shell calls once per frame where it applies the
//! settings; everything else asks [`reduced`] or uses [`animate_bool`] / [`fade`].

use eframe::egui;

/// How long every fade of the chrome takes, in seconds: hover actions, bars, row tints.
pub const FADE: f32 = 0.12;

/// How often the Windows "Show animations" setting is read again, in seconds.
pub const OS_POLL_SECS: f64 = 30.0;

/// What the context remembers: the setting, and the last answer from Windows.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Motion {
    /// `[ui] reduce_motion`.
    config: bool,
    /// Windows has animations off, as of `os_read_at`.
    os_reduced: bool,
    /// Context time of the last read of the OS setting; `None` before the first.
    os_read_at: Option<f64>,
}

impl Motion {
    /// Whether the OS setting is due to be read again at `now`.
    fn os_stale(&self, now: f64) -> bool {
        self.os_read_at.is_none_or(|at| now - at >= OS_POLL_SECS)
    }

    fn reduced(&self) -> bool {
        self.config || self.os_reduced
    }
}

fn slot() -> egui::Id {
    egui::Id::unique("camdeck.motion")
}

fn load(ctx: &egui::Context) -> Motion {
    ctx.data(|d| d.get_temp::<Motion>(slot()))
        .unwrap_or_default()
}

fn store(ctx: &egui::Context, m: Motion) {
    ctx.data_mut(|d| d.insert_temp(slot(), m));
}

/// Records the `[ui] reduce_motion` setting. Cheap: call it every frame.
pub fn set_from_config(ctx: &egui::Context, reduce: bool) {
    let m = load(ctx);
    if m.config != reduce {
        store(
            ctx,
            Motion {
                config: reduce,
                ..m
            },
        );
    }
}

/// Whether motion is reduced: the setting is on, or Windows has animations off.
pub fn reduced(ctx: &egui::Context) -> bool {
    let mut m = load(ctx);
    let now = ctx.input(|i| i.time);
    if m.os_stale(now) {
        m.os_reduced = os_reduces_motion();
        m.os_read_at = Some(now);
        store(ctx, m);
    }
    m.reduced()
}

/// The length of a fade now: [`FADE`], or 0 (an instant change) while motion is reduced.
pub fn fade_secs(ctx: &egui::Context) -> f32 {
    if reduced(ctx) { 0.0 } else { FADE }
}

/// `egui`'s `animate_bool_with_time` over [`fade_secs`]: eases toward `target` over [`FADE`], or
/// jumps to it while motion is reduced. Use it for every show/hide fade of the chrome.
pub fn animate_bool(ctx: &egui::Context, id: egui::Id, target: bool) -> f32 {
    ctx.animate_bool_with_time(id, target, fade_secs(ctx))
}

/// The strength `t` (0 to 1) of an effect that eases in, or 1 (fully applied) while motion is
/// reduced, so a pulse or fade-in is never left half-way on screen.
pub fn fade(ctx: &egui::Context, t: f32) -> f32 {
    if reduced(ctx) { 1.0 } else { t }
}

/// Whether Windows says animations are off ("Show animations in Windows" in Accessibility >
/// Visual effects). `false` when the answer cannot be read, and under test, so the unit
/// tests do not depend on the machine they run on.
fn os_reduces_motion() -> bool {
    #[cfg(all(windows, not(test)))]
    {
        os::animations_enabled().is_some_and(|on| !on)
    }
    #[cfg(not(all(windows, not(test))))]
    {
        false
    }
}

#[cfg(windows)]
#[allow(unsafe_code)] // one FFI call; see the SAFETY note.
mod os {
    use windows::Win32::UI::WindowsAndMessaging::{
        SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
    };

    /// The Windows "client area animation" setting, or `None` when the call fails.
    pub fn animations_enabled() -> Option<bool> {
        let mut on: i32 = 1;
        // SAFETY: `on` is a live 4-byte BOOL that outlives the call, and
        // `SPI_GETCLIENTAREAANIMATION` writes exactly one BOOL to `pvparam`.
        unsafe {
            SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                Some(std::ptr::from_mut(&mut on).cast()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
        }
        .ok()
        .map(|()| on != 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A context that has had its frame time advanced to `time`.
    fn at(ctx: &egui::Context, time: f64) {
        let input = egui::RawInput {
            time: Some(time),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |_| {});
        out.textures_delta.clear();
    }

    #[test]
    fn motion_is_full_until_the_setting_or_the_os_says_otherwise() {
        let ctx = egui::Context::default();
        assert!(!reduced(&ctx));
        set_from_config(&ctx, true);
        assert!(reduced(&ctx), "the setting alone reduces motion");
        set_from_config(&ctx, false);
        assert!(!reduced(&ctx), "turning it off brings motion back");
    }

    #[test]
    fn the_os_setting_alone_reduces_motion_and_is_not_read_every_frame() {
        let m = Motion::default();
        assert!(m.os_stale(0.0), "never read: read now");
        let read = Motion {
            os_reduced: true,
            os_read_at: Some(10.0),
            ..m
        };
        assert!(read.reduced(), "the OS answer reduces motion on its own");
        assert!(!read.os_stale(10.0 + OS_POLL_SECS - 0.1));
        assert!(read.os_stale(10.0 + OS_POLL_SECS));
        let ctx = egui::Context::default();
        store(&ctx, read);
        assert!(reduced(&ctx));
        assert_eq!(load(&ctx).os_read_at, Some(10.0), "fresh answer kept");
    }

    #[test]
    fn the_setting_survives_the_os_being_read_again() {
        let ctx = egui::Context::default();
        set_from_config(&ctx, true);
        at(&ctx, 100.0);
        assert!(reduced(&ctx));
        assert!(load(&ctx).config);
        assert!(load(&ctx).os_read_at.is_some());
    }

    #[test]
    fn a_fade_takes_the_shared_length_or_none_when_reduced() {
        let ctx = egui::Context::default();
        assert_eq!(fade_secs(&ctx), FADE);
        set_from_config(&ctx, true);
        assert_eq!(fade_secs(&ctx), 0.0);
        assert_eq!(FADE, 0.12, "the one UI DNA fade (ui-dna 4)");
    }

    #[test]
    fn fade_is_fully_applied_when_reduced() {
        let ctx = egui::Context::default();
        assert_eq!(fade(&ctx, 0.3), 0.3);
        set_from_config(&ctx, true);
        assert_eq!(fade(&ctx, 0.3), 1.0);
    }

    #[test]
    fn animate_bool_eases_normally_and_jumps_when_reduced() {
        let id = egui::Id::unique("test.fade");
        let eased = egui::Context::default();
        at(&eased, 1.0);
        let _ = animate_bool(&eased, id, false);
        at(&eased, 1.0);
        let mid = animate_bool(&eased, id, true);
        assert!(mid < 1.0, "a fade in is not instant: {mid}");

        let reduced_ctx = egui::Context::default();
        set_from_config(&reduced_ctx, true);
        at(&reduced_ctx, 1.0);
        let _ = animate_bool(&reduced_ctx, id, false);
        assert_eq!(animate_bool(&reduced_ctx, id, true), 1.0);
        assert_eq!(animate_bool(&reduced_ctx, id, false), 0.0);
    }

    #[cfg(windows)]
    #[test]
    fn windows_animation_query_never_panics() {
        // Hosts without an interactive desktop (services, some CI runners) fail the call,
        // so `None` is a valid answer; the query only has to return without panicking.
        let _answer: Option<bool> = os::animations_enabled();
    }
}
